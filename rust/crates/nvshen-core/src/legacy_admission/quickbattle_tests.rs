use super::*;

fn identity() -> String {
    crate::spending::identity("fixture", "gjx", 7, "ns_300").unwrap()
}

fn caretaker(identity: &str) -> Value {
    json!({"schema":1,"enabled":false,"roles":{
        (identity):{"daily_state":"done","daily_blocked":{},"daily_finalization_blocked":false}
    }})
}

fn state(used: u8) -> Value {
    json!({
        "fast_combat_num":used,"fast_combat_max":3,
        "auto_num":0,"auto_num_max":10,"is_auto_combat":0,
        "fast_combat_add_time":0,"fast_combat_w_num":0,
        "fast_combat_p_num":0,"fast_combat_free_num":0,"is_holiday":0
    })
}

fn receipt() -> Value {
    json!({"schema":1,"identity":[7,"ns_300"],"pending":null,"confirmed":[]})
}

fn write_receipt(folder: &Path, value: &Value) -> PathBuf {
    let directory = folder.join("quick_battle_receipts");
    std::fs::create_dir_all(&directory).unwrap();
    let path = directory.join(format!("{}.json", receipt_key(7, "ns_300")));
    std::fs::write(&path, serde_json::to_vec(value).unwrap()).unwrap();
    path
}

#[test]
fn python_json_hash_uses_role_only_default_spaces_ascii_and_surrogate_pairs() {
    let cases = [
        ("ns_300", r#"[7, "ns_300"]"#),
        ("a\"b\\c", r#"[7, "a\"b\\c"]"#),
        ("n\n\t", r#"[7, "n\n\t"]"#),
        ("ns_\u{4e2d}\u{1f642}", r#"[7, "ns_\u4e2d\ud83d\ude42"]"#),
        ("\u{7f}\u{2028}", r#"[7, "\u007f\u2028"]"#),
    ];
    for (server, encoded) in cases {
        assert_eq!(python_role_json(7, server), encoded);
        assert_eq!(
            receipt_key(7, server),
            format!("{:x}", Sha256::digest(encoded.as_bytes()))
        );
    }
    assert_ne!(receipt_key(7, "ns_300"), identity());
}

#[test]
fn canonical_real_fast_alias_and_compatibility_alias_keep_unresolved_daily_fences() {
    for alias in ALIASES {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("unattended.json");
        let mut data = caretaker(&identity());
        data["roles"][identity().as_str()]["daily_blocked"][*alias] = json!("unknown");
        let raw = serde_json::to_vec(&data).unwrap();
        std::fs::write(&path, &raw).unwrap();
        for _ in 0..2 {
            assert!(QuickGuard::acquire(folder.path(), &identity(), 7, "ns_300").is_err());
            assert_eq!(std::fs::read(&path).unwrap(), raw);
        }
    }
    for (field, value) in [
        ("daily_state", json!("reserved")),
        ("daily_state", json!("blocked")),
        ("daily_state", json!("future")),
        ("daily_finalization_blocked", json!(true)),
    ] {
        let folder = tempfile::tempdir().unwrap();
        let mut data = caretaker(&identity());
        data["roles"][identity().as_str()][field] = value;
        std::fs::write(
            folder.path().join("unattended.json"),
            serde_json::to_vec(&data).unwrap(),
        )
        .unwrap();
        assert!(QuickGuard::acquire(folder.path(), &identity(), 7, "ns_300").is_err());
    }
}

#[test]
fn unknown_original_receipt_never_clears_across_reacquire_or_recorded_old_day() {
    let folder = tempfile::tempdir().unwrap();
    let mut value = receipt();
    value["pending"] = json!({
        "day":"2020-01-01","before":state(0),"items":0,"gold":2000,"cost":50
    });
    let path = write_receipt(folder.path(), &value);
    let raw = std::fs::read(&path).unwrap();
    for _ in 0..2 {
        assert!(QuickGuard::acquire(folder.path(), &identity(), 7, "ns_300").is_err());
        assert_eq!(std::fs::read(&path).unwrap(), raw);
    }
}

#[test]
fn original_schema_identity_pending_and_confirmed_shapes_are_required() {
    for fault in [
        "schema",
        "identity",
        "pending",
        "confirmed",
        "confirmed-row",
    ] {
        let folder = tempfile::tempdir().unwrap();
        let mut value = receipt();
        match fault {
            "schema" => value["schema"] = json!(2),
            "identity" => value["identity"] = json!([8, "ns_300"]),
            "pending" => {
                value.as_object_mut().unwrap().remove("pending");
            }
            "confirmed" => value["confirmed"] = json!({}),
            _ => value["confirmed"] = json!([{"day":"2020-01-01","cost":50}]),
        }
        let path = write_receipt(folder.path(), &value);
        let before = std::fs::read(&path).unwrap();
        assert!(QuickGuard::acquire(folder.path(), &identity(), 7, "ns_300").is_err());
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }
}

#[test]
fn duplicate_top_or_nested_receipt_authority_and_trailing_bytes_are_rejected() {
    let folder = tempfile::tempdir().unwrap();
    let path = write_receipt(folder.path(), &receipt());
    let mut valid = receipt();
    valid["confirmed"] = json!([{
        "day":"2020-01-01","before":state(0),"after":state(1),"cost":50
    }]);
    let nested = serde_json::to_string(&valid).unwrap().replacen(
        "\"fast_combat_num\":0",
        "\"fast_combat_num\":0,\"fast_combat_num\":0",
        1,
    );
    for raw in [
        r#"{"schema":1,"identity":[7,"ns_300"],"pending":null,"pending":{},"confirmed":[]}"#,
        r#"{"schema":1,"schema":1,"identity":[7,"ns_300"],"pending":null,"confirmed":[]}"#,
        r#"{"schema":1,"identity":[7,"ns_300"],"pending":null,"confirmed":[]} extra"#,
        nested.as_str(),
    ] {
        std::fs::write(&path, raw).unwrap();
        assert!(QuickGuard::acquire(folder.path(), &identity(), 7, "ns_300").is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), raw);
    }
}

#[test]
fn confirmed_original_fifty_tier_is_read_only_but_invalid_transition_is_not_empty() {
    for fault in ["none", "date", "cost", "transition", "free"] {
        let folder = tempfile::tempdir().unwrap();
        let mut value = receipt();
        value["confirmed"] = json!([{
            "day":"2020-01-01","before":state(0),"after":state(1),"cost":50
        }]);
        match fault {
            "date" => value["confirmed"][0]["day"] = json!("2020-02-31"),
            "cost" => value["confirmed"][0]["cost"] = json!(100),
            "transition" => value["confirmed"][0]["after"]["fast_combat_w_num"] = json!(1),
            "free" => value["confirmed"][0]["before"]["fast_combat_free_num"] = json!(1),
            _ => {}
        }
        let path = write_receipt(folder.path(), &value);
        let before = std::fs::read(&path).unwrap();
        let result = QuickGuard::acquire(folder.path(), &identity(), 7, "ns_300");
        if fault == "none" {
            let guard = result.unwrap();
            guard.check().unwrap();
            assert_eq!(guard.source(), folder.path());
            assert!(guard.evidence()["receiptSha256"].is_string());
        } else {
            assert!(result.is_err(), "{fault}");
        }
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }
}

#[test]
fn owned_locks_exclude_original_writers_and_same_role_even_with_other_account_digest() {
    let folder = tempfile::tempdir().unwrap();
    let guard = QuickGuard::acquire(folder.path(), &identity(), 7, "ns_300").unwrap();
    let writer = OpenOptions::new()
        .read(true)
        .write(true)
        .open(folder.path().join("unattended.lock"))
        .unwrap();
    assert!(FileExt::try_lock_exclusive(&writer).is_err());
    let other_identity = crate::spending::identity("other", "gjx", 7, "ns_300").unwrap();
    assert!(QuickGuard::acquire(folder.path(), &other_identity, 7, "ns_300").is_err());
    let other_role = QuickGuard::acquire(folder.path(), &other_identity, 8, "ns_300").unwrap();
    drop(guard);
    assert!(FileExt::try_lock_exclusive(&writer).is_err());
    drop(other_role);
    FileExt::try_lock_exclusive(&writer).unwrap();
    assert!(QuickGuard::acquire(folder.path(), &identity(), 7, "ns_300").is_err());
    FileExt::unlock(&writer).unwrap();
    assert!(QuickGuard::acquire(folder.path(), &identity(), 7, "ns_300").is_ok());
}

#[test]
fn fresh_creation_deletion_whitespace_or_same_stamp_receipt_edit_stops_existing_guard() {
    for fault in ["created", "deleted", "whitespace", "same-stamp"] {
        let folder = tempfile::tempdir().unwrap();
        let mut value = receipt();
        value["confirmed"] = json!([{
            "day":"2020-01-01","before":state(0),"after":state(1),"cost":50
        }]);
        let path = if fault == "created" {
            folder
                .path()
                .join("quick_battle_receipts")
                .join(format!("{}.json", receipt_key(7, "ns_300")))
        } else {
            write_receipt(folder.path(), &value)
        };
        let guard = QuickGuard::acquire(folder.path(), &identity(), 7, "ns_300").unwrap();
        match fault {
            "created" => {
                std::fs::write(&path, serde_json::to_vec(&receipt()).unwrap()).unwrap();
            }
            "deleted" => std::fs::remove_file(&path).unwrap(),
            "whitespace" => {
                let mut raw = std::fs::read(&path).unwrap();
                raw.push(b' ');
                std::fs::write(&path, raw).unwrap();
            }
            _ => {
                let original = std::fs::metadata(&path).unwrap().modified().unwrap();
                value["confirmed"][0]["day"] = json!("2021-01-01");
                std::fs::write(&path, serde_json::to_vec(&value).unwrap()).unwrap();
                File::options()
                    .write(true)
                    .open(&path)
                    .unwrap()
                    .set_times(std::fs::FileTimes::new().set_modified(original))
                    .unwrap();
            }
        }
        assert!(guard.check().is_err(), "{fault}");
    }
}

#[test]
fn caretaker_projection_recheck_catches_same_length_and_restored_timestamp_changes() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("unattended.json");
    let data = caretaker(&identity());
    std::fs::write(&path, serde_json::to_vec(&data).unwrap()).unwrap();
    let guard = QuickGuard::acquire(folder.path(), &identity(), 7, "ns_300").unwrap();
    let modified = std::fs::metadata(&path).unwrap().modified().unwrap();
    let before = std::fs::read_to_string(&path).unwrap();
    let changed = before.replace("\"done\"", "\"oops\"");
    assert_ne!(before, changed);
    assert_eq!(before.len(), changed.len());
    std::fs::write(&path, changed).unwrap();
    File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_times(std::fs::FileTimes::new().set_modified(modified))
        .unwrap();
    assert!(guard.check().is_err());
}

#[test]
fn replacing_owned_lock_identity_cannot_silently_transfer_the_guard() {
    for name in ["caretaker", "receipt"] {
        let folder = tempfile::tempdir().unwrap();
        let guard = QuickGuard::acquire(folder.path(), &identity(), 7, "ns_300").unwrap();
        let path = if name == "caretaker" {
            folder.path().join("unattended.lock")
        } else {
            guard.receipt_path.with_extension("lock")
        };
        let backup = path.with_extension("previous");
        if std::fs::rename(&path, backup).is_ok() {
            std::fs::write(&path, b"").unwrap();
            assert!(guard.check().is_err(), "{name}");
        } else {
            guard.check().unwrap();
        }
    }
}

#[test]
fn invalid_identity_or_oversized_receipt_never_gets_a_clear_admission() {
    let folder = tempfile::tempdir().unwrap();
    for (account, rid, server) in [
        ("invalid".to_string(), 7, "ns_300"),
        (identity(), 0, "ns_300"),
        (identity(), 7, ""),
    ] {
        assert!(QuickGuard::acquire(folder.path(), &account, rid, server).is_err());
    }
    assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 0);
    let path = write_receipt(folder.path(), &receipt());
    OpenOptions::new()
        .write(true)
        .open(&path)
        .unwrap()
        .set_len(MAX_RECEIPT_BYTES + 1)
        .unwrap();
    assert!(QuickGuard::acquire(folder.path(), &identity(), 7, "ns_300").is_err());
    assert_eq!(
        std::fs::metadata(&path).unwrap().len(),
        MAX_RECEIPT_BYTES + 1
    );
}

#[cfg(unix)]
#[test]
fn redirected_folder_receipt_directory_and_receipt_file_are_refused() {
    use std::os::unix::fs::{symlink, MetadataExt};
    let base = tempfile::tempdir().unwrap();
    let source = base.path().join("source");
    let outside = base.path().join("outside");
    std::fs::create_dir_all(&source).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    let alias = base.path().join("alias");
    symlink(&source, &alias).unwrap();
    assert!(QuickGuard::acquire(&alias, &identity(), 7, "ns_300").is_err());
    let receipt_dir = source.join("quick_battle_receipts");
    symlink(&outside, &receipt_dir).unwrap();
    assert!(QuickGuard::acquire(&source, &identity(), 7, "ns_300").is_err());
    std::fs::remove_file(&receipt_dir).unwrap();
    std::fs::create_dir(&receipt_dir).unwrap();
    let external_receipt = write_receipt(&outside, &receipt());
    let path = receipt_dir.join(format!("{}.json", receipt_key(7, "ns_300")));
    symlink(&external_receipt, &path).unwrap();
    assert!(QuickGuard::acquire(&source, &identity(), 7, "ns_300").is_err());
    assert!(std::fs::metadata(&external_receipt).unwrap().ino() > 0);
}

#[cfg(windows)]
#[test]
fn redirected_folder_and_receipt_directory_are_refused_without_writing_to_target() {
    let base = tempfile::tempdir().unwrap();
    let source = base.path().join("source");
    let outside = base.path().join("outside");
    std::fs::create_dir_all(&source).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    let alias = base.path().join("alias");
    for (link, target) in [
        (alias.clone(), source.clone()),
        (source.join("quick_battle_receipts"), outside.clone()),
    ] {
        let output = std::process::Command::new("cmd.exe")
            .args(["/d", "/c", "mklink", "/j"])
            .arg(&link)
            .arg(&target)
            .output()
            .unwrap();
        assert!(output.status.success(), "temporary junction setup failed");
    }
    assert!(QuickGuard::acquire(&alias, &identity(), 7, "ns_300").is_err());
    assert!(QuickGuard::acquire(&source, &identity(), 7, "ns_300").is_err());
    assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 0);
}

#[test]
fn quickbattle_readonly_preflight_keeps_missing_locks_and_receipt_directory_absent(){
    let folder=tempfile::tempdir().unwrap();
    let held=QuickPreflight::capture(folder.path(),&identity(),7,"ns_300").unwrap();held.check().unwrap();
    assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(),0);drop(held);
    assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(),0);
}
#[test]
fn quickbattle_readonly_preflight_retains_real_exclusion_and_refuses_late_lock_or_receipt_replacement(){
    let folder=tempfile::tempdir().unwrap();
    let held=QuickPreflight::capture(folder.path(),&identity(),7,"ns_300").unwrap();
    std::fs::create_dir(folder.path().join("quick_battle_receipts")).unwrap();
    std::fs::write(held.receipt_path.with_extension("lock"),b"").unwrap();assert!(held.check().is_err());drop(held);
    let runtime=QuickGuard::acquire(folder.path(),&identity(),7,"ns_300").unwrap();
    assert!(QuickPreflight::capture(folder.path(),&identity(),7,"ns_300").is_err());drop(runtime);
    let path=write_receipt(folder.path(),&receipt());let held=QuickPreflight::capture(folder.path(),&identity(),7,"ns_300").unwrap();
    let raw=std::fs::read(&path).unwrap();std::fs::rename(&path,path.with_extension("original")).unwrap();std::fs::write(&path,&raw).unwrap();
    assert!(held.check().is_err());assert_eq!(std::fs::read(path).unwrap(),raw);
}
