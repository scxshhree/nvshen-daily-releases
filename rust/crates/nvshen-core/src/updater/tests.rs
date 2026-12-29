use super::*;
#[cfg(windows)]
#[path="guildboss_replacement_tests.rs"]
mod guildboss_replacement_tests;
#[cfg(windows)]
#[path="usegift_combo_tests.rs"]
mod usegift_combo_tests;
use base64::{engine::general_purpose::STANDARD, Engine};
use ed25519_dalek::{Signer, SigningKey};
use serde_json::{json, Value};
use tokio_util::sync::CancellationToken;

fn pe(architecture: Architecture, marker: u8) -> Vec<u8> {
    let mut bytes = vec![marker; 128];
    bytes[..2].copy_from_slice(b"MZ");
    bytes[60..64].copy_from_slice(&64_u32.to_le_bytes());
    bytes[64..68].copy_from_slice(b"PE\0\0");
    let machine: u16 = match architecture {
        Architecture::X86_64 => 0x8664,
        Architecture::Aarch64 => 0xaa64,
        Architecture::X86 => 0x14c,
    };
    bytes[68..70].copy_from_slice(&machine.to_le_bytes());
    bytes[84..86].copy_from_slice(&2_u16.to_le_bytes());
    bytes[86..88].copy_from_slice(&2_u16.to_le_bytes());
    let magic: u16 = if architecture == Architecture::X86 {
        0x10b
    } else {
        0x20b
    };
    bytes[88..90].copy_from_slice(&magic.to_le_bytes());
    bytes
}
fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
fn sign(value: &mut Value, key: &SigningKey) {
    let bytes = crate::policy::version::canonical(value).unwrap();
    value["signature"] = Value::String(STANDARD.encode(key.sign(&bytes).to_bytes()));
}
fn documents(bytes: &[u8], architecture: Architecture) -> (SigningKey, Value, Value) {
    let key = SigningKey::from_bytes(&rand::random::<[u8; 32]>());
    let mut release = json!({"schema":1,"product":"nvshen-daily","version":"0.3.0","build":"tauri-test",
        "sequence":build_sequence().unwrap()+1,"size":bytes.len(),"sha256":digest(bytes),
        "url":"https://github.com/scxshhree/nvshen-daily-releases/releases/download/fixture/NvshenDaily.exe",
        "notes":"fixture","published_at":1,"signature":""});
    sign(&mut release, &key);
    let mut policy = json!({"schema":1,"product":"nvshen-daily","revision":10,"minimum_sequence":1,
        "allow_rollback":false,"release":release,"signature":""});
    sign(&mut policy, &key);
    let mut artifact = json!({"schema":1,"product":"nvshen-daily","runtime":"tauri-2","platform":"windows",
        "architecture":architecture,"sequence":build_sequence().unwrap()+1,"release_sha256":digest(bytes),"signature":""});
    sign(&mut artifact, &key);
    (key, policy, artifact)
}
fn parsed(bytes: &[u8]) -> VerifiedUpdate {
    let (key, policy, artifact) = documents(bytes, Architecture::X86_64);
    parse(&key, &policy, &artifact, build_sequence().unwrap()).unwrap()
}
fn parse(
    key: &SigningKey,
    policy: &Value,
    artifact: &Value,
    installed: u64,
) -> Result<VerifiedUpdate> {
    VerifiedUpdate::fixture_parse(
        &serde_json::to_vec(policy).unwrap(),
        &serde_json::to_vec(artifact).unwrap(),
        installed,
        Architecture::X86_64,
        &key.verifying_key(),
    )
}

#[test]
fn updater_test_key_is_not_accepted_by_production_verifier() {
    let bytes = pe(Architecture::X86_64, 1);
    let (key, policy, artifact) = documents(&bytes, Architecture::X86_64);
    assert!(parse(&key, &policy, &artifact, build_sequence().unwrap()).is_ok());
    assert!(VerifiedUpdate::parse(
        &serde_json::to_vec(&policy).unwrap(),
        &serde_json::to_vec(&artifact).unwrap(),
        build_sequence().unwrap(),
        Architecture::X86_64,
        None
    )
    .is_err());
}
#[test]
fn updater_rejects_tampering_in_each_signature_and_cross_release_artifacts() {
    let bytes = pe(Architecture::X86_64, 1);
    let (key, policy, artifact) = documents(&bytes, Architecture::X86_64);
    for pointer in ["/revision", "/release/sequence", "/release/size"] {
        let mut bad = policy.clone();
        *bad.pointer_mut(pointer).unwrap() = json!(999);
        assert!(parse(&key, &bad, &artifact, build_sequence().unwrap()).is_err());
    }
    let mut bad = artifact.clone();
    bad["runtime"] = json!("python");
    assert!(parse(&key, &policy, &bad, build_sequence().unwrap()).is_err());
    sign(&mut bad, &key);
    assert!(parse(&key, &policy, &bad, build_sequence().unwrap()).is_err());
    let mut bad = artifact.clone();
    bad["release_sha256"] = json!("0".repeat(64));
    sign(&mut bad, &key);
    assert!(parse(&key, &policy, &bad, build_sequence().unwrap()).is_err());
}
#[test]
fn updater_architecture_platform_and_extra_fields_are_signed_and_checked() {
    let bytes = pe(Architecture::X86_64, 1);
    let (key, policy, artifact) = documents(&bytes, Architecture::X86_64);
    for (field, value) in [
        ("architecture", json!("aarch64")),
        ("platform", json!("linux")),
        ("extra", json!(true)),
    ] {
        let mut bad = artifact.clone();
        bad[field] = value;
        sign(&mut bad, &key);
        assert!(parse(&key, &policy, &bad, build_sequence().unwrap()).is_err());
    }
}
#[test]
fn updater_equal_older_and_explicit_signed_rollback_keep_original_semantics() {
    let bytes = pe(Architecture::X86_64, 1);
    let (key, mut policy, artifact) = documents(&bytes, Architecture::X86_64);
    assert!(parse(&key, &policy, &artifact, build_sequence().unwrap() + 1).is_err());
    assert!(parse(&key, &policy, &artifact, build_sequence().unwrap() + 2).is_err());
    policy["allow_rollback"] = json!(true);
    sign(&mut policy, &key);
    assert!(parse(&key, &policy, &artifact, build_sequence().unwrap() + 2).is_ok());
}
#[test]
fn updater_only_fixed_https_release_urls_and_trusted_redirects_are_allowed() {
    for url in [
        "http://github.com/scxshhree/nvshen-daily-releases/releases/download/a/b.exe",
        "https://github.com/other/repo/releases/download/a/b.exe",
        "https://evil.invalid/a.exe",
        "https://user:secret@github.com/scxshhree/nvshen-daily-releases/releases/download/a/b.exe",
        "https://github.com:444/scxshhree/nvshen-daily-releases/releases/download/a/b.exe",
    ] {
        assert!(manifest::trusted_url(url, true).is_err());
    }
    assert!(manifest::trusted_url(
        "https://release-assets.githubusercontent.com/x?signed=1",
        false
    )
    .is_ok());
    assert!(manifest::trusted_url("https://release-assets.githubusercontent.com/x", true).is_err());
}
#[test]
fn updater_pe_rejects_machine_dll_invalid_offset_and_truncation() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("fixture.exe");
    let good = pe(Architecture::X86_64, 1);
    fs::write(&file, &good).unwrap();
    assert!(Architecture::X86_64.check_pe(&file).is_ok());
    assert!(Architecture::Aarch64.check_pe(&file).is_err());
    for fault in [0, 1, 2, 3] {
        let mut bad = good.clone();
        match fault {
            0 => bad[0] = 0,
            1 => bad[60..64].copy_from_slice(&u32::MAX.to_le_bytes()),
            2 => bad[86..88].copy_from_slice(&0x2002_u16.to_le_bytes()),
            _ => bad.truncate(80),
        }
        fs::write(&file, bad).unwrap();
        assert!(Architecture::X86_64.check_pe(&file).is_err());
    }
}
#[test]
fn updater_streaming_saves_only_complete_hashed_architecture_checked_payload() {
    let folder = tempfile::tempdir().unwrap();
    let bytes = pe(Architecture::X86_64, 3);
    let cancel = CancellationToken::new();
    let path = download::fixture_stream(
        folder.path(),
        &[&bytes[..3], &bytes[3..80], &bytes[80..]],
        128,
        &digest(&bytes),
        Architecture::X86_64,
        &cancel,
    )
    .unwrap();
    assert_eq!(fs::read(path).unwrap(), bytes);
    assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 1);
}
#[test]
fn updater_stream_cancel_wrong_size_hash_and_arch_leave_no_installable_file() {
    let bytes = pe(Architecture::X86_64, 3);
    for fault in [0, 1, 2, 3, 4] {
        let folder = tempfile::tempdir().unwrap();
        let cancel = CancellationToken::new();
        if fault == 0 {
            cancel.cancel();
        }
        let size = match fault {
            1 => 127,
            2 => 129,
            _ => 128,
        };
        let checksum = if fault == 3 {
            "0".repeat(64)
        } else {
            digest(&bytes)
        };
        let arch = if fault == 4 {
            Architecture::Aarch64
        } else {
            Architecture::X86_64
        };
        assert!(
            download::fixture_stream(folder.path(), &[&bytes], size, &checksum, arch, &cancel)
                .is_err()
        );
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 0);
    }
}
#[test]
fn updater_stream_does_not_clobber_existing_payload() {
    let folder = tempfile::tempdir().unwrap();
    fs::write(folder.path().join("payload.exe"), b"keep").unwrap();
    let bytes = pe(Architecture::X86_64, 3);
    assert!(download::fixture_stream(
        folder.path(),
        &[&bytes],
        128,
        &digest(&bytes),
        Architecture::X86_64,
        &CancellationToken::new()
    )
    .is_err());
    assert_eq!(
        fs::read(folder.path().join("payload.exe")).unwrap(),
        b"keep"
    );
}
fn transaction_fixture() -> (tempfile::TempDir, PathBuf, PathBuf, Vec<u8>, VerifiedUpdate) {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("NvshenDaily.exe");
    fs::write(&target, pe(Architecture::X86_64, 1)).unwrap();
    for name in [
        "settings.json",
        "accounts.dat",
        "diamond_spending.sqlite3",
        "receipts.json",
    ] {
        if name=="diamond_spending.sqlite3" {
            let db=rusqlite::Connection::open(dir.path().join(name)).unwrap();db.execute_batch("PRAGMA user_version=73").unwrap();drop(db);
            fs::write(dir.path().join("expected-ledger-fixture.bin"),fs::read(dir.path().join(name)).unwrap()).unwrap();
        }else {fs::write(dir.path().join(name), format!("preserve:{name}")).unwrap();}
    }
    let folder = dir
        .path()
        .join("app_updates")
        .join("tauri-v1")
        .join("0".repeat(32));
    fs::create_dir_all(&folder).unwrap();
    let bytes = pe(Architecture::X86_64, 2);
    fs::write(folder.join("payload.exe"), &bytes).unwrap();
    let update = parsed(&bytes);
    (dir, target, folder, bytes, update)
}
fn assert_data_untouched(dir: &Path) {
    for name in [
        "settings.json",
        "accounts.dat",
        "diamond_spending.sqlite3",
        "receipts.json",
    ] {
        if name=="diamond_spending.sqlite3" {
            assert_eq!(fs::read(dir.join(name)).unwrap(),fs::read(dir.join("expected-ledger-fixture.bin")).unwrap());continue;
        }
        assert_eq!(
            fs::read_to_string(dir.join(name)).unwrap(),
            format!("preserve:{name}")
        );
    }
}
#[cfg(windows)]
#[test]
fn updater_transaction_rechecks_latest_policy_anchor_under_lock_before_child_or_backup() {
    let (dir, target, folder, payload, update) = transaction_fixture();
    let original = fs::read(&target).unwrap();
    let root = folder.parent().unwrap();
    let path = root.join("last-policy.json");
    let changed = b"unverified-new-anchor-after-the-earlier-snapshot";
    fs::write(&path, changed).unwrap();
    let mut checks = 0;
    let result = apply::fixture_transaction(&folder, &target, &update, |_, _| {
        checks += 1;
        Err("a stale transaction must stop before executing a candidate".into())
    });
    assert!(result.is_err());
    assert_eq!(checks, 0);
    assert_eq!(fs::read(&target).unwrap(), original);
    assert_eq!(fs::read(folder.join("payload.exe")).unwrap(), payload);
    assert_eq!(fs::read(&path).unwrap(), changed);
    assert!(!root.join("backups").exists());
    assert!(!folder.join("result.json").exists());
    assert_data_untouched(dir.path());
}
#[cfg(windows)]
#[test]
fn updater_real_file_replace_checks_twice_and_preserves_settings_accounts_and_transactions() {
    let (dir, target, folder, bytes, update) = transaction_fixture();
    let old = fs::read(&target).unwrap();
    let mut checks = 0;
    let receipt = apply::fixture_transaction(&folder, &target, &update, |path, expected| {
        checks += 1;
        assert_eq!(hash(path).unwrap(), expected);
        Ok(())
    })
    .unwrap();
    assert!(receipt.passed);
    assert!(!receipt.rolled_back);
    assert_eq!(checks, 2);
    assert_eq!(fs::read(&target).unwrap(), bytes);
    let backups: Vec<_> = fs::read_dir(folder.parent().unwrap().join("backups"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    assert_eq!(backups.len(), 1);
    assert_eq!(fs::read(&backups[0]).unwrap(), old);
    assert_data_untouched(dir.path());
}
#[cfg(windows)]
#[test]
fn updater_post_replacement_failure_restores_exact_old_exe_and_records_rollback() {
    let (dir, target, folder, _, update) = transaction_fixture();
    let old = fs::read(&target).unwrap();
    let mut checks = 0;
    let receipt = apply::fixture_transaction(&folder, &target, &update, |_, _| {
        checks += 1;
        if checks == 2 {
            Err("fixture postcheck".into())
        } else {
            Ok(())
        }
    })
    .unwrap();
    assert!(!receipt.passed);
    assert!(receipt.rolled_back);
    assert_eq!(fs::read(target).unwrap(), old);
    assert_data_untouched(dir.path());
    let saved: apply::ApplyReceipt =
        serde_json::from_slice(&fs::read(folder.join("result.json")).unwrap()).unwrap();
    assert!(saved.rolled_back);
    let update_root = folder.parent().unwrap();
    assert!(!update_root.join("last-backup-retention.json").exists());
    assert!(!update_root.join("last-completed-cleanup.json").exists());
    assert!(folder.join("payload.exe").is_file());
}
#[cfg(windows)]
#[test]
fn updater_failed_precheck_never_replaces_or_creates_old_version_backup() {
    let (_dir, target, folder, _, update) = transaction_fixture();
    let old = fs::read(&target).unwrap();
    assert!(
        apply::fixture_transaction(&folder, &target, &update, |_, _| Err(
            "fixture precheck".into()
        ))
        .is_err()
    );
    assert_eq!(fs::read(target).unwrap(), old);
    assert!(!folder.parent().unwrap().join("backups").exists());
}
#[cfg(windows)]
#[test]
fn updater_payload_or_target_change_during_precheck_is_not_overwritten() {
    for mutate_target in [false, true] {
        let (_dir, target, folder, _, update) = transaction_fixture();
        let path = if mutate_target {
            target.clone()
        } else {
            folder.join("payload.exe")
        };
        assert!(
            apply::fixture_transaction(&folder, &target, &update, |_, _| {
                fs::write(&path, b"external edit").unwrap();
                Ok(())
            })
            .is_err()
        );
        assert_eq!(fs::read(path).unwrap(), b"external edit");
    }
}
#[cfg(windows)]
#[test]
fn updater_external_change_after_replace_is_preserved_instead_of_blind_rollback() {
    let (_dir, target, folder, _, update) = transaction_fixture();
    let mut checks = 0;
    assert!(
        apply::fixture_transaction(&folder, &target, &update, |_, _| {
            checks += 1;
            if checks == 2 {
                fs::write(&target, b"external edit").unwrap();
                Err("postcheck".into())
            } else {
                Ok(())
            }
        })
        .is_err()
    );
    assert_eq!(fs::read(target).unwrap(), b"external edit");
}
#[test]
fn updater_retention_keeps_five_owned_backups_and_leaves_unrelated_files() {
    let folder = tempfile::tempdir().unwrap();
    let backups = folder.path().join("backups");
    fs::create_dir(&backups).unwrap();
    super::retention::fixture_backup_set(folder.path()).unwrap();
    fs::write(backups.join("previous-my-copy.exe"), b"keep").unwrap();
    fs::write(backups.join("notes.json"), b"keep").unwrap();
    apply::fixture_prune(folder.path()).unwrap();
    assert_eq!(fs::read_dir(&backups).unwrap().count(), 7);
    assert_eq!(
        fs::read(backups.join("previous-my-copy.exe")).unwrap(),
        b"keep"
    );
}
#[test]
fn updater_shared_lock_rejects_parallel_replacement() {
    let folder = tempfile::tempdir().unwrap();
    let first = UpdateLock::acquire(folder.path()).unwrap();
    assert!(UpdateLock::acquire(folder.path()).is_err());
    drop(first);
    assert!(UpdateLock::acquire(folder.path()).is_ok());
}
#[test]
fn updater_cli_does_not_capture_normal_tauri_start_and_rejects_malformed_modes() {
    assert!(run_cli_mode([OsString::from("app.exe")]).is_none());
    assert!(run_cli_mode([OsString::from("app.exe"), OsString::from("--normal")]).is_none());
    assert_eq!(
        run_cli_mode([
            OsString::from("app.exe"),
            OsString::from("--apply-tauri-update")
        ]),
        Some(1)
    );
}
#[cfg(windows)]
#[test]
fn updater_original_process_handle_identity_refuses_pid_reuse_and_live_exit() {
    let target = canonical_exe(&std::env::current_exe().unwrap()).unwrap();
    let identity = process::Identity::current(&target).unwrap();
    let mut value = serde_json::to_value(&identity).unwrap();
    value["created"] = json!(value["created"].as_u64().unwrap() + 1);
    let reused: process::Identity = serde_json::from_value(value).unwrap();
    assert!(process::Parent::capture(&reused, &target).is_err());
    assert!(process::Parent::capture(&identity, &target)
        .unwrap()
        .wait(std::time::Duration::ZERO)
        .is_err());
}

use std::ffi::OsString;

#[test]
fn updater_selfcheck_refuses_arbitrary_output_and_nonce_paths() {
    let dir = tempfile::tempdir().unwrap();
    let report = dir.path().join("settings.json");
    assert!(apply::fixture_local_check(&report, &"0".repeat(32)).is_err());
    assert!(!report.exists());
    let folder = dir.path().join("app_updates/tauri-v1").join("0".repeat(32));
    fs::create_dir_all(&folder).unwrap();
    assert!(
        apply::fixture_local_check(&folder.join("selfcheck-good.json"), &"1".repeat(32)).is_err()
    );
    let good = folder.join("selfcheck-good.json");
    apply::fixture_local_check(&good, &"0".repeat(32)).unwrap();
    let value: Value = serde_json::from_slice(&fs::read(&good).unwrap()).unwrap();
    assert_eq!(value["sequence"], build_sequence().unwrap());
    assert_eq!(value["nonce"], "0".repeat(32));
    assert!(apply::fixture_local_check(&good, &"0".repeat(32)).is_err());
}

#[cfg(windows)]
#[test]
fn updater_native_child_process() {
    let Ok(mode) = std::env::var("NVSHEN_UPDATE_TEST_MODE") else {
        return;
    };
    if mode == "selfcheck" {
        assert_eq!(run_cli_mode([
            std::env::current_exe().unwrap().into_os_string(),
            "--tauri-update-selfcheck".into(),
            std::env::var_os("NVSHEN_UPDATE_TEST_REPORT").unwrap(),
            std::env::var_os("NVSHEN_UPDATE_TEST_NONCE").unwrap(),
            std::env::var_os("NVSHEN_UPDATE_TEST_SETTINGS_STAMP").unwrap(),
        ]), Some(0));
        return;
    }
    let folder = PathBuf::from(std::env::var_os("NVSHEN_UPDATE_TEST_FOLDER").unwrap());
    if mode == "parent" {
        fs::write(folder.join("parent-ready"), b"ready").unwrap();
        let start = std::time::Instant::now();
        while !folder.join("release-parent").exists() {
            assert!(start.elapsed() < std::time::Duration::from_secs(20));
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        return;
    }
    let fixture: Value =
        serde_json::from_slice(&fs::read(folder.join("fixture.json")).unwrap()).unwrap();
    let key_bytes: Vec<u8> = serde_json::from_value(fixture["publicKey"].clone()).unwrap();
    let key = ed25519_dalek::VerifyingKey::from_bytes(&key_bytes.try_into().unwrap()).unwrap();
    let target: PathBuf = serde_json::from_value(fixture["target"].clone()).unwrap();
    if mode == "resume" {
        assert!(!apply::fixture_resume(&target, &key).unwrap());
        assert!(folder.join("result.json").is_file());
        return;
    }
    if mode == "resume-reject" {
        let error = apply::fixture_resume(&target, &key).unwrap_err();
        assert!(error.contains("物理身份"), "{error}");
        assert!(!folder.join("result.json").exists());
        return;
    }
    assert_eq!(mode, "helper");
    let update = VerifiedUpdate::fixture_parse(
        &serde_json::to_vec(&fixture["policy"]).unwrap(),
        &serde_json::to_vec(&fixture["artifact"]).unwrap(),
        fixture["installedSequence"].as_u64().unwrap(),
        Architecture::current().unwrap(),
        &key,
    )
    .unwrap();
    let identity: process::Identity = serde_json::from_value(fixture["identity"].clone()).unwrap();
    let receipt = apply::fixture_native(
        &folder,
        &target,
        &update,
        &identity,
        fixture["failPostcheck"] == true,
        fixture["productionPayload"] == true,
        fixture["interruptPostcheck"] == true,
    )
    .unwrap();
    assert_eq!(receipt.passed, fixture["failPostcheck"] != true);
}

#[cfg(windows)]
#[test]
fn updater_native_process_exit_then_replace_and_rollback_use_real_exe_children() {
    updater_native_replace_and_rollback(false, false);
}

#[cfg(windows)]
#[test]
#[ignore = "requires the real Tauri EXE in NVSHEN_UPDATE_TEST_PAYLOAD"]
fn updater_local_workspace_native_process_exit_replace_and_rollback() {
    assert!(std::env::var_os("NVSHEN_UPDATE_TEST_PAYLOAD").is_some());
    updater_native_replace_and_rollback(true, false);
}

#[cfg(windows)]
#[test]
#[ignore = "requires a lower-sequence Tauri EXE in NVSHEN_UPDATE_TEST_PAYLOAD"]
fn updater_publisher_signed_downgrade_preserves_native_workspace_and_pending_writes() {
    assert!(std::env::var_os("NVSHEN_UPDATE_TEST_PAYLOAD").is_some());
    updater_native_replace_and_rollback(true, true);
}

#[cfg(windows)]
fn updater_native_replace_and_rollback(local_workspace: bool, publisher_rollback: bool) {
    use std::process::{Child, Command, Stdio};
    use std::time::{Duration, Instant};
    struct ChildGuard(Child);
    impl Drop for ChildGuard {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    fn command(exe: &Path, mode: &str, folder: &Path) -> Command {
        use std::os::windows::process::CommandExt;
        let mut command = Command::new(exe);
        command
            .args([
                "--exact",
                "updater::tests::updater_native_child_process",
                "--nocapture",
            ])
            .env("NVSHEN_UPDATE_TEST_MODE", mode)
            .env("NVSHEN_UPDATE_TEST_FOLDER", folder)
            .stdin(Stdio::null())
            .stdout(Stdio::from(fs::File::create(folder.join(format!("{mode}-stdout.log"))).unwrap()))
            .stderr(Stdio::from(fs::File::create(folder.join(format!("{mode}-stderr.log"))).unwrap()))
            .creation_flags(0x08000000);
        command
    }
    fn await_file(path: &Path) {
        let start = Instant::now();
        while !path.exists() {
            assert!(
                start.elapsed() < Duration::from_secs(15),
                "missing {}; parent_stdout={:?}; parent_stderr={:?}; helper_stdout={:?}; helper_stderr={:?}",
                path.display(),
                fs::read_to_string(path.parent().unwrap().join("parent-stdout.log")),
                fs::read_to_string(path.parent().unwrap().join("parent-stderr.log")),
                fs::read_to_string(path.parent().unwrap().join("helper-stdout.log")),
                fs::read_to_string(path.parent().unwrap().join("helper-stderr.log"))
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    // Debug libtest embeds all modules and can exceed the real manifest limit.
    // A separately built helper runs the production CLI instead of libtest.
    let production_payload = if local_workspace {
        Some(PathBuf::from(std::env::var_os("NVSHEN_UPDATE_TEST_PAYLOAD").unwrap()))
    } else {
        None
    };
    let cases: &[(bool, bool)] = if publisher_rollback {
        &[(false, false)]
    } else if local_workspace {
        &[(false, false), (true, false)]
    } else {
        &[(false, false), (true, false), (false, true)]
    };
    for &(fail, interrupt) in cases {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("NvshenDaily.exe");
        let original = std::env::current_exe().unwrap();
        fs::copy(&original, &target).unwrap();
        let target = canonical_exe(&target).unwrap();
        let folder = dir.path().join("app_updates/tauri-v1").join("0".repeat(32));
        fs::create_dir_all(&folder).unwrap();
        let helper = folder.join("helper.exe");
        fs::copy(&original, &helper).unwrap();
        let mut bytes = fs::read(production_payload.as_deref().unwrap_or(&original)).unwrap();
        if production_payload.is_none() {
            bytes.extend_from_slice(b"NVSHEN-UPDATER-NATIVE-TEST-OVERLAY");
        }
        let payload = folder.join("payload.exe");
        fs::write(&payload, &bytes).unwrap();
        let architecture = Architecture::current().unwrap();
        let mut release_sequence = build_sequence().unwrap();
        let mut installed_sequence = release_sequence - 1;
        if production_payload.is_some() {
            use std::os::windows::process::CommandExt;
            let report = folder.join("selfcheck-sequence.json");
            let nonce = folder.file_name().unwrap();
            assert!(Command::new(&payload)
                .arg("--tauri-update-selfcheck").arg(&report).arg(nonce)
                .stdin(Stdio::null()).creation_flags(0x08000000)
                .status().unwrap().success());
            let check: Value = serde_json::from_slice(&fs::read(&report).unwrap()).unwrap();
            assert_eq!(check["schema"], 1);
            assert_eq!(check["runtime"], "tauri-2");
            assert_eq!(check["nonce"], nonce.to_str().unwrap());
            assert_eq!(check["sha256"], digest(&bytes));
            assert_eq!(check["architecture"], json!(architecture));
            release_sequence = check["sequence"].as_u64().unwrap();
            if publisher_rollback {
                installed_sequence = build_sequence().unwrap();
                assert!(release_sequence < installed_sequence, "payload must have a lower embedded sequence");
            } else {
                installed_sequence = release_sequence.checked_sub(1).unwrap();
            }
        }
        let (key, mut policy, mut artifact) = documents(&bytes, architecture);
        policy["release"]["sequence"] = json!(release_sequence);
        sign(&mut policy["release"], &key);
        artifact["sequence"] = json!(release_sequence);
        sign(&mut artifact, &key);
        sign(&mut policy, &key);
        if publisher_rollback {
            let parse = |document: &Value| VerifiedUpdate::fixture_parse(
                &serde_json::to_vec(document).unwrap(), &serde_json::to_vec(&artifact).unwrap(),
                installed_sequence, architecture, &key.verifying_key(),
            );
            assert!(parse(&policy).is_err());
            policy["revision"] = json!(11);
            policy["minimum_sequence"] = json!(release_sequence);
            policy["allow_rollback"] = json!(true);
            assert!(parse(&policy).is_err());
            sign(&mut policy, &key);
            let signed = parse(&policy).unwrap();
            assert_eq!(signed.release.sequence, release_sequence);
            assert_eq!(signed.installed_sequence, installed_sequence);
        }
        let old = hash(&target).unwrap();
        let settings_path = dir.path().join("update-settings.protected");
        apply::fixture_current_settings(&settings_path);
        let store = crate::settings::Store::new(settings_path.clone());
        let ledger_path = if local_workspace {
            let saved = store.snapshot().unwrap();
            store.create_local_workspace(saved.revision.as_deref()).unwrap();
            store.legacy_source().unwrap().unwrap()
        } else {
            dir.path().to_owned()
        }.join("diamond_spending.sqlite3");
        let role = crate::accounts::Binding {
            rid: 7122, server_id: "ns_300".into(), name: "Update fixture".into(),
        };
        let accounts_path = dir.path().join("accounts-v1.json");
        let accounts = crate::accounts::Store::new(accounts_path.clone());
        let mut account = crate::accounts::NewAccount::temporary(
            "update-fixture".into(), "synthetic-password".into(), crate::login::Channel::Gjx,
        );
        account.binding = Some(role.clone());
        accounts.add(None, account).unwrap();
        const AT: i64 = 1_800_000_000;
        let spending = if publisher_rollback {
            use crate::spending::{Gate, Options, Policy};
            let gate = Gate::new(&ledger_path, "update-fixture", "gjx", role.rid,
                &role.server_id, Policy::default()).unwrap();
            let mut confirmed = gate.begin("dispatch", 30, 5000, AT, Options::default()).unwrap();
            confirmed.mark_sent(AT).unwrap();
            confirmed.confirm(30, 4).unwrap();
            let mut pending = gate.begin("dispatch", 40, 5000, AT, Options::default()).unwrap();
            pending.mark_sent(AT).unwrap();
            drop(pending);
            Some(gate)
        } else {
            let db = rusqlite::Connection::open(&ledger_path).unwrap();
            db.execute_batch("PRAGMA user_version=73").unwrap();
            None
        };
        let history_path = dir.path().join(crate::history::migration::LEAF);
        let history = crate::history::Store::new(&history_path);
        let mut record = crate::history::Record::failed_attempt(&role, vec!["sign".into()], "Interrupted".into());
        record.results.push(crate::history::Outcome {
            task: "mail".into(), kind: crate::free_rewards::Kind::Pending, done: 0,
            remaining_rewards: 0, detail: "Awaiting verification".into(), observations: vec![],
        });
        record.verification.push(crate::history::Verification {
            task: "mail".into(), write_result_unknown: true, mirror_finalization_pending: false,
        });
        history.append(&record).unwrap();
        let rewards_path = dir.path().join("free-rewards-v1.sqlite3");
        let rewards = crate::receipts::Journal::new(&rewards_path);
        let reward_identity = crate::spending::identity("update-fixture", "gjx", role.rid, &role.server_id).unwrap();
        let mut reward = rewards.reserve(&reward_identity, crate::receipts::FreeAction::DailyGift,
            "update-fixture", AT, &json!({"status":0})).unwrap();
        reward.cancel_unsent().unwrap();
        drop(reward);
        let data_paths = [&ledger_path, &settings_path, &accounts_path, &history_path, &rewards_path];
        let original_data = data_paths.map(|path| fs::read(path).unwrap());
        let settings_revision = store.snapshot().unwrap().revision;
        let mut parent = ChildGuard(command(&target, "parent", &folder).spawn().unwrap());
        await_file(&folder.join("parent-ready"));
        let identity = process::Identity::inspect(parent.0.id()).unwrap();
        let fixture = json!({"publicKey":key.verifying_key().to_bytes().to_vec(),"policy":policy,"artifact":artifact,
            "target":target,"identity":identity,"failPostcheck":fail,"productionPayload":production_payload.is_some(),
            "interruptPostcheck":interrupt,
            "installedSequence":installed_sequence});
        atomic_json(&folder.join("fixture.json"), &fixture).unwrap();
        let mut child = ChildGuard(command(&helper, "helper", &folder).spawn().unwrap());
        await_file(&folder.join("captured.json"));
        assert_eq!(hash(&target).unwrap(), old);
        assert!(child.0.try_wait().unwrap().is_none());
        fs::write(folder.join("release-parent"), b"exit").unwrap();
        assert!(parent.0.wait().unwrap().success());
        if interrupt {
            await_file(&folder.join("interrupted-postcheck"));
            assert!(!folder.join("result.json").exists());
            assert_eq!(hash(&target).unwrap(), digest(&bytes));
            child.0.kill().unwrap();
            assert!(!child.0.wait().unwrap().success());

            let journal_path = folder.join("replacement-journal.json");
            let mut journal: Value = serde_json::from_slice(&fs::read(&journal_path).unwrap()).unwrap();
            let backup: PathBuf = serde_json::from_value(journal["backup"].clone()).unwrap();
            assert_eq!(hash(&backup).unwrap(), old);
            let held_backup = backup.with_extension("kept");
            fs::rename(&backup, &held_backup).unwrap();
            fs::hard_link(&helper, &backup).unwrap();
            assert_eq!(hash(&backup).unwrap(), old);
            let mut reject = ChildGuard(command(&target, "resume-reject", &folder).spawn().unwrap());
            assert!(reject.0.wait().unwrap().success(), "{:?}",
                fs::read_to_string(folder.join("resume-reject-stderr.log")));
            fs::remove_file(&backup).unwrap();
            fs::rename(&held_backup, &backup).unwrap();

            // Only the sealed checkpoint, not the display journal, selects the backup.
            journal["backup"] = json!(dir.path().join("unrelated.exe"));
            atomic_json(&journal_path, &journal).unwrap();
            child = ChildGuard(command(&target, "resume", &folder).spawn().unwrap());
        }
        let start = Instant::now();
        let status = loop {
            if let Some(status) = child.0.try_wait().unwrap() {
                break status;
            }
            // This outer test supervises two native selfchecks plus hashing and
            // copying the complete unoptimized test EXE. Each production
            // selfcheck still retains its separate30s limit; parent exit180s.
            assert!(start.elapsed() < Duration::from_secs(120));
            std::thread::sleep(Duration::from_millis(20));
        };
        assert!(status.success(), "helper stdout: {:?}, stderr: {:?}, resumed stderr: {:?}",
            fs::read_to_string(folder.join("helper-stdout.log")),
            fs::read_to_string(folder.join("helper-stderr.log")),
            fs::read_to_string(folder.join("resume-stderr.log")));
        assert_eq!(data_paths.map(|path| fs::read(path).unwrap()), original_data);
        assert_eq!(store.snapshot().unwrap().revision, settings_revision);
        let reopened = accounts.snapshot().unwrap();
        assert_eq!(reopened.accounts[0].primary_role.as_ref(), Some(&role));
        assert!(history.get(&record.id).unwrap().unwrap().verification[0].write_result_unknown);
        let receipt: apply::ApplyReceipt =
            serde_json::from_slice(&fs::read(folder.join("result.json")).unwrap()).unwrap();
        assert_eq!(receipt.passed, !fail);
        assert_eq!(receipt.rolled_back, fail);
        assert_eq!(receipt.sequence, release_sequence);
        assert_eq!(
            hash(&target).unwrap(),
            if fail { old.clone() } else { digest(&bytes) }
        );
        if local_workspace {
            assert_eq!(store.legacy_source().unwrap().as_deref(), ledger_path.parent());
            assert!(!dir.path().join("diamond_spending.sqlite3").exists());
        }
        if let Some(gate) = spending {
            let view = crate::diamond_ledger::read(&ledger_path, &reopened.accounts, AT).unwrap();
            let totals = &view.rows[0].totals;
            assert_eq!((totals.spent, totals.income, totals.pending), (30, 4, 40));
            assert!(matches!(
                gate.begin("dispatch", 40, 5000, AT + 86400, crate::spending::Options::default()),
                Err(crate::spending::Error::Pending)
            ));
            let journal: Value = serde_json::from_slice(
                &fs::read(folder.join("replacement-journal.json")).unwrap(),
            ).unwrap();
            let backup: PathBuf = serde_json::from_value(journal["backup"].clone()).unwrap();
            assert_eq!(hash(&backup).unwrap(), old);
        }
    }
}

#[cfg(windows)]
#[test]
fn updater_update_lock_refuses_file_or_directory_replacement_until_release() {
    let parent = tempfile::tempdir().unwrap();
    let root = parent.path().join("updates");
    fs::create_dir(&root).unwrap();
    let lock = UpdateLock::acquire(&root).unwrap();
    let path = root.join("update.lock");
    let before = lock_file_id(&File::open(&path).unwrap()).unwrap();
    assert!(fs::rename(&path, root.join("detached.lock")).is_err());
    assert!(fs::remove_file(&path).is_err());
    assert!(fs::rename(&root, parent.path().join("detached-updates")).is_err());
    assert!(before == lock_file_id(&File::open(&path).unwrap()).unwrap());
    assert!(UpdateLock::acquire(&root).is_err());
    drop(lock);
    fs::rename(&path, root.join("retired.lock")).unwrap();
    let fresh = UpdateLock::acquire(&root).unwrap();
    assert!(before != lock_file_id(&File::open(&path).unwrap()).unwrap());
    drop(fresh);
}
#[cfg(windows)]
#[test]
fn updater_install_lease_refuses_stage_or_lock_replacement_and_releases_normally() {
    let parent = tempfile::tempdir().unwrap();
    let folder = parent.path().join("00000000000000000000000000000001");
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join("payload.exe"), b"retained").unwrap();
    let lease = super::retention::helper_lease(&folder).unwrap();
    let path = folder.join("install.lock");
    let before = lock_file_id(&File::open(&path).unwrap()).unwrap();
    assert!(fs::rename(&path, folder.join("detached.lock")).is_err());
    assert!(fs::remove_file(&path).is_err());
    assert!(fs::rename(&folder, parent.path().join("detached-stage")).is_err());
    assert!(super::retention::helper_lease(&folder).is_err());
    assert_eq!(fs::read(folder.join("payload.exe")).unwrap(), b"retained");
    assert!(before == lock_file_id(&File::open(&path).unwrap()).unwrap());
    drop(lease);
    fs::rename(&path, folder.join("retired.lock")).unwrap();
    let fresh = super::retention::helper_lease(&folder).unwrap();
    assert!(before != lock_file_id(&File::open(&path).unwrap()).unwrap());
    drop(fresh);
}
#[cfg(windows)]
#[tokio::test]
async fn updater_precancelled_public_download_refuses_before_replay_or_path_creation() {
    let parent = tempfile::tempdir().unwrap();
    let missing = parent.path().join("never-created/application.exe");
    let update = parsed(&pe(Architecture::X86_64, 1));
    let cancel = CancellationToken::new();
    cancel.cancel();
    // This test-key object cannot replay under the production key. Cancellation
    // must win before replay, filesystem access, adoption, pruning or HTTP.
    let error = super::download::stage_update(&update, &missing, &cancel).await.unwrap_err();
    assert_eq!(error, "更新下载已取消");
    assert!(!parent.path().join("never-created").exists());
    assert_eq!(fs::read_dir(parent.path()).unwrap().count(), 0);
}


#[cfg(windows)]
#[test]
fn updater_local_workspace_keeps_bound_records_on_replacement_and_postcheck_rollback() {
    use crate::{accounts, diamond_ledger, login::Channel, settings, spending};
    const AT: i64 = 1_800_000_000;
    for rollback in [false, true] {
        let data = tempfile::tempdir().unwrap();
        let settings_path = data.path().join("settings-v1.protected");
        let store = settings::Store::new(settings_path.clone());
        let saved = store.create_local_workspace(None).unwrap();
        let saved = store.save_workspace(
            saved.revision.as_deref(),
            settings::Workspace { dense: true, auto_reconnect: false, full_approval: false },
            vec!["sign".into()],
        ).unwrap();
        let source = store.legacy_source().unwrap().unwrap();
        let lock = source.join("unattended.lock");
        let ledger = source.join("diamond_spending.sqlite3");
        let accounts_path = data.path().join("accounts-v1.json");
        let role = accounts::Binding { rid: 7122, server_id: "ns_300".into(), name: "fixture".into() };
        let mut account = accounts::NewAccount::temporary("update-workspace".into(), "synthetic-password".into(), Channel::Gjx);
        account.binding = Some(role.clone());
        let accounts = accounts::Store::new(accounts_path.clone());
        let original_accounts = accounts.add(None, account).unwrap();
        let spending = spending::Gate::new(&ledger, "update-workspace", "gjx", role.rid, &role.server_id, spending::Policy::default()).unwrap();
        let options = spending::Options::default();
        let mut confirmed = spending.begin("dispatch", 30, 5000, AT, options).unwrap();
        confirmed.mark_sent(AT).unwrap();
        confirmed.confirm(30, 4).unwrap();
        let mut pending = spending.begin("dispatch", 40, 5000, AT, options).unwrap();
        pending.mark_sent(AT).unwrap();
        drop(pending);
        let files = [&settings_path, &accounts_path, &ledger];
        let original = files.map(|path| fs::read(path).unwrap());
        let (_exe_root, target, folder, payload, update) = transaction_fixture();
        let old = fs::read(&target).unwrap();
        let mut checks = 0;
        let receipt = apply::fixture_transaction_bound(&folder, &target, &update, &store, || Ok(()), |path, _| {
            checks += 1;
            let proof = store.guildboss_update_source().unwrap();
            assert!(proof["localWorkspaceLock"].is_object());
            assert_eq!(proof["journalPath"], json!(ledger));
            crate::settings::Store::guildboss_update_source_current(&proof).unwrap();
            let competing = rusqlite::Connection::open(&ledger).unwrap();
            competing.busy_timeout(std::time::Duration::ZERO).unwrap();
            assert!(competing.execute_batch("BEGIN IMMEDIATE").is_err());
            let owner = OpenOptions::new().read(true).write(true).open(&lock).unwrap();
            assert!(fs2::FileExt::try_lock_exclusive(&owner).is_err());
            assert_eq!(files.map(|path| fs::read(path).unwrap()), original);
            if rollback && path == target { Err("injected postcheck failure".into()) } else { Ok(()) }
        }).unwrap();
        assert_eq!(checks, 2);
        assert_eq!((receipt.passed, receipt.rolled_back), (!rollback, rollback));
        assert_eq!(fs::read(&target).unwrap(), if rollback { old } else { payload });
        assert_eq!(files.map(|path| fs::read(path).unwrap()), original);
        assert_eq!(fs::metadata(lock).unwrap().len(), 0);
        assert!(!source.join("task_params.json").exists());
        assert!(!data.path().join("diamond_spending.sqlite3").exists());
        assert_eq!(store.snapshot().unwrap().revision, saved.revision);
        let reopened = accounts.snapshot().unwrap();
        assert_eq!(reopened.accounts, original_accounts.accounts);
        let view = diamond_ledger::read(&ledger, &reopened.accounts, AT).unwrap();
        let totals = &view.rows[0].totals;
        assert_eq!((totals.spent, totals.income, totals.pending), (30, 4, 40));
        assert!(matches!(spending.begin("dispatch", 40, 5000, AT + 86400, options), Err(spending::Error::Pending)));
    }
}

#[cfg(windows)]
#[test]
fn updater_local_workspace_refuses_an_equal_replacement_lock_after_parent_exit() {
    let data = tempfile::tempdir().unwrap();
    let settings = data.path().join("settings-v1.protected");
    let store = crate::settings::Store::new(settings.clone());
    store.create_local_workspace(None).unwrap();
    let source = store.legacy_source().unwrap().unwrap();
    let original_settings = fs::read(&settings).unwrap();
    let lock = source.join("unattended.lock");
    let (_exe_root, target, folder, payload, update) = transaction_fixture();
    let old = fs::read(&target).unwrap();
    let mut checks = 0;
    let result = apply::fixture_transaction_bound(&folder, &target, &update, &store, || {
        fs::rename(&lock, source.join("original.lock")).unwrap();
        fs::File::create(&lock).unwrap();
        Ok(())
    }, |_, _| { checks += 1; Ok(()) });
    assert!(result.is_err());
    assert_eq!(checks, 0);
    assert_eq!(fs::read(&target).unwrap(), old);
    assert_eq!(fs::read(folder.join("payload.exe")).unwrap(), payload);
    assert!(!folder.parent().unwrap().join("backups").exists());
    assert_eq!(fs::read(settings).unwrap(), original_settings);
    assert!(source.join("original.lock").is_file());
    assert!(!source.join("task_params.json").exists());
    assert!(!source.join("diamond_spending.sqlite3").exists());
}

#[cfg(windows)]
#[test]
fn updater_local_workspace_refuses_late_account_or_history_write_before_replacement() {
    use crate::{accounts, history, login::Channel, settings};
    for leaf in ["accounts-v1.json", history::migration::LEAF] {
        let data = tempfile::tempdir().unwrap();
        let store = settings::Store::new(data.path().join("settings-v1.protected"));
        store.create_local_workspace(None).unwrap();
        let path = data.path().join(leaf);
        assert!(!path.exists());
        let (_exe_root, target, folder, payload, update) = transaction_fixture();
        let original = fs::read(&target).unwrap();
        let mut checks = 0;
        let result = apply::fixture_transaction_bound(&folder, &target, &update, &store, || {
            if leaf == "accounts-v1.json" {
                let account = accounts::NewAccount::temporary(
                    "late-fixture".into(), "synthetic-password".into(), Channel::Gjx,
                );
                accounts::Store::new(path.clone()).add(None, account).unwrap();
            } else {
                let role = accounts::Binding { rid: 7, server_id: "ns_300".into(), name: "Late fixture".into() };
                let record = history::Record::failed_attempt(&role, vec!["sign".into()], "Interrupted".into());
                history::Store::new(&path).append(&record).unwrap();
            }
            Ok(())
        }, |_, _| { checks += 1; Ok(()) });
        assert!(result.unwrap_err().contains("账号或执行历史已变化"));
        assert_eq!(checks, 0);
        assert_eq!(fs::read(&target).unwrap(), original);
        assert_eq!(fs::read(folder.join("payload.exe")).unwrap(), payload);
        assert!(path.is_file());
        assert!(!folder.parent().unwrap().join("backups").exists());
    }
}

#[cfg(windows)]
#[test]
fn updater_default_store_absent_settings_parent_binds_initialized_owner_without_default_config_or_database_through_success_and_rollback() {
    for rollback in [false,true] {
        let data=tempfile::tempdir().unwrap();
        let parent=data.path().join("never-created/app-data");
        let settings=parent.join("settings-v1.protected");
        let store=crate::settings::Store::new(settings.clone());
        let snapshot=serde_json::to_value(store.snapshot().unwrap()).unwrap();
        assert!(snapshot["revision"].is_null());assert!(store.legacy_source().unwrap().is_none());
        let absent_source=store.guildboss_update_source().unwrap();
        assert!(absent_source["settingsParent"].is_null());
        assert_eq!(absent_source["journalIdentity"]["exists"],false);
        assert!(!parent.exists());assert_eq!(fs::read_dir(data.path()).unwrap().count(),0);
        let (_exe_root,target,folder,payload,update)=transaction_fixture();
        let old=fs::read(&target).unwrap();let actual=parent.join("diamond_spending.sqlite3");
        let mut checks=0;
        let receipt=apply::fixture_transaction_bound(&folder,&target,&update,&store,|| {
            assert!(parent.is_dir());assert!(!settings.exists());assert!(!actual.exists());
            let protected:String=serde_json::from_slice(&fs::read(folder.join("guildboss-source.protected")).unwrap()).unwrap();
            let proof:Value=serde_json::from_slice(&crate::credentials::unprotect(&protected).unwrap()).unwrap();
            assert!(!proof["source"]["settingsParent"].is_null());
            assert_eq!(proof["source"]["journalIdentity"]["exists"],false);
            crate::settings::Store::guildboss_update_source_current(&proof["source"])?;
            let mut names=fs::read_dir(&parent).unwrap().map(|entry|entry.unwrap().file_name().to_string_lossy().into_owned()).collect::<Vec<_>>();
            names.sort();assert_eq!(names,vec!["settings-v1.lock".to_string()]);assert!(!parent.join("unattended.lock").exists());
            Ok(())
        },|_,_| {
            checks+=1;assert!(!settings.exists());assert!(!actual.exists());
            if rollback&&checks==2 {Err("default Store post-swap check refused".into())}else{Ok(())}
        }).unwrap();
        assert_eq!(checks,2);assert_eq!(receipt.passed,!rollback);assert_eq!(receipt.rolled_back,rollback);
        assert_eq!(fs::read(&target).unwrap(),if rollback {old}else{payload});
        assert!(!settings.exists());assert!(!actual.exists());
        for suffix in ["-journal","-wal","-shm"] {assert!(!parent.join(format!("diamond_spending.sqlite3{suffix}")).exists());}
        for name in ["task_params.json","gui_state.json","unattended_settings.json","daily_presets.json","task_param_presets.json"] {assert!(!parent.join(name).exists());}
        assert_eq!(serde_json::to_value(store.snapshot().unwrap()).unwrap(),snapshot);
        assert!(store.legacy_source().unwrap().is_none());
    }
}

#[cfg(windows)]
#[test]
fn updater_default_store_late_equal_default_parent_replacement_refuses_before_child_backup_or_swap_without_creating_foreign_locks() {
    let data=tempfile::tempdir().unwrap();let parent=data.path().join("default-app-data");
    let retained=data.path().join("retained-original-parent");
    let settings=parent.join("settings-v1.protected");let store=crate::settings::Store::new(settings.clone());
    assert!(store.snapshot().unwrap().revision.is_none());assert!(!parent.exists());
    let (_exe_root,target,folder,payload,update)=transaction_fixture();let old=fs::read(&target).unwrap();let mut checks=0;
    let result=apply::fixture_transaction_bound(&folder,&target,&update,&store,|| {
        fs::rename(&parent,&retained).map_err(|error|error.to_string())?;
        fs::create_dir(&parent).map_err(|error|error.to_string())?;
        fs::write(parent.join("keep"),b"foreign directory evidence").map_err(|error|error.to_string())?;
        Ok(())
    },|_,_|{checks+=1;Ok(())});
    assert!(result.is_err());assert_eq!(checks,0);
    assert_eq!(fs::read(parent.join("keep")).unwrap(),b"foreign directory evidence");
    assert_eq!(fs::read_dir(&parent).unwrap().count(),1);
    assert_eq!(fs::read(retained.join("settings-v1.lock")).unwrap(),b"");
    assert!(!retained.join("unattended.lock").exists());
    assert!(!settings.exists());assert!(!parent.join("diamond_spending.sqlite3").exists());
    assert!(!retained.join("settings-v1.protected").exists());assert!(!retained.join("diamond_spending.sqlite3").exists());
    assert_eq!(fs::read(target).unwrap(),old);assert_eq!(fs::read(folder.join("payload.exe")).unwrap(),payload);
    assert!(!folder.parent().unwrap().join("backups").exists());
}

#[cfg(windows)]
#[test]
fn updater_default_store_late_imported_source_refuses_before_child_backup_or_swap_and_preserves_new_original_settings() {
    let data=tempfile::tempdir().unwrap();let parent=data.path().join("default-app-data");
    let settings=parent.join("settings-v1.protected");let store=crate::settings::Store::new(settings.clone());
    let source=data.path().join("late-real-source");fs::create_dir(&source).unwrap();
    let config=source.join("task_params.json");let config_bytes=b"{\"guildboss\":{\"want\":0}}";
    fs::write(&config,config_bytes).unwrap();assert!(store.snapshot().unwrap().revision.is_none());assert!(!parent.exists());
    let (_exe_root,target,folder,payload,update)=transaction_fixture();let old=fs::read(&target).unwrap();let mut checks=0;
    let published=std::cell::RefCell::new(Vec::new());
    let result=apply::fixture_transaction_bound(&folder,&target,&update,&store,|| {
        store.import_folder(None,&source)?;*published.borrow_mut()=fs::read(&settings).map_err(|error|error.to_string())?;
        Ok(())
    },|_,_|{checks+=1;Ok(())});
    assert!(result.is_err());assert_eq!(checks,0);assert!(!published.borrow().is_empty());
    assert_eq!(fs::read(&settings).unwrap(),*published.borrow());assert_eq!(fs::read(&config).unwrap(),config_bytes);
    let canonical_source=source.canonicalize().unwrap();
    assert_eq!(store.legacy_source().unwrap().as_deref(),Some(canonical_source.as_path()));
    assert!(!parent.join("diamond_spending.sqlite3").exists());assert!(!source.join("diamond_spending.sqlite3").exists());
    assert_eq!(fs::read(target).unwrap(),old);assert_eq!(fs::read(folder.join("payload.exe")).unwrap(),payload);
    assert!(!folder.parent().unwrap().join("backups").exists());
}

#[cfg(all(test,windows))]
#[path="joint_reward_replacement_tests.rs"]mod joint_reward_replacement;
