use super::*;
use serde_json::{json, Value};

fn clear() -> Value {
    json!({"version":1,"role":[7,"ns_300"],"pending":null})
}

fn pending(command: u16) -> Value {
    json!({"version":1,"role":[7,"ns_300"],"pending":{
        "command":command,"day":20760,"tower":951,"count":0,"buy_count":0,
    }})
}

fn write_raw(folder: &Path, raw: &[u8]) -> PathBuf {
    let path = receipt_path(folder, 7, "ns_300").unwrap();
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, raw).unwrap();
    path
}

fn write_value(folder: &Path, value: &Value) -> PathBuf {
    write_raw(folder, &serde_json::to_vec(value).unwrap())
}

#[test]
fn python_identity_format_is_exact_including_spaces_quotes_and_unicode() {
    assert_eq!(role_json(7, "ns_300").unwrap(), r#"[7, "ns_300"]"#);
    assert_eq!(role_json(7, "ns_\"x\\").unwrap(), r#"[7, "ns_\"x\\"]"#);
    assert_eq!(
        role_json(7, "\u{4e2d}\u{1f680}").unwrap(),
        r#"[7, "\u4e2d\ud83d\ude80"]"#
    );
    for server in ["", "\n", "a\u{7f}"] {
        assert_eq!(role_json(7, server), Err(Error::Identity));
    }
    assert_eq!(role_json(0, "ns_300"), Err(Error::Identity));
    assert_eq!(role_json(7, &"x".repeat(257)), Err(Error::Identity));
}

#[test]
fn inspection_of_missing_receipt_and_directory_creates_nothing() {
    let folder = tempfile::tempdir().unwrap();
    let snapshot = inspect(folder.path(), 7, "ns_300").unwrap();
    assert!(!snapshot.blocked());
    assert!(!snapshot.has_pending());
    assert!(!snapshot.has_lock());
    snapshot.recheck().unwrap();
    assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 0);
}

#[test]
fn invalid_source_or_identity_never_creates_paths() {
    let folder = tempfile::tempdir().unwrap();
    let absent = folder.path().join("missing");
    assert_eq!(inspect(&absent, 7, "ns_300").unwrap_err(), Error::Path);
    assert_eq!(
        inspect(folder.path(), 0, "ns_300").unwrap_err(),
        Error::Identity
    );
    assert!(!absent.exists());
    assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 0);
}

#[test]
fn exact_clear_receipt_remains_byte_identical_after_rechecks() {
    let folder = tempfile::tempdir().unwrap();
    let raw = b"{\"pending\":null,\"role\":[7,\"ns_300\"],\"version\":1}\r\n";
    let path = write_raw(folder.path(), raw);
    let snapshot = inspect(folder.path(), 7, "ns_300").unwrap();
    assert!(!snapshot.blocked());
    snapshot.recheck().unwrap();
    assert_eq!(std::fs::read(path).unwrap(), raw);
}

#[test]
fn either_old_purchase_or_sweep_pending_remains_blocking_across_reopen() {
    let folder = tempfile::tempdir().unwrap();
    for command in [11321, 11324] {
        let value = pending(command);
        let path = write_value(folder.path(), &value);
        let before = std::fs::read(&path).unwrap();
        let snapshot = inspect(folder.path(), 7, "ns_300").unwrap();
        assert!(snapshot.has_pending());
        assert!(snapshot.blocked());
        assert!(!snapshot.has_lock());
        snapshot.recheck().unwrap();
        assert_eq!(inspect(folder.path(), 7, "ns_300").unwrap(), snapshot);
        assert_eq!(std::fs::read(path).unwrap(), before);
    }
}

#[test]
fn existing_lock_without_receipt_is_not_treated_as_expired_or_removed() {
    let folder = tempfile::tempdir().unwrap();
    let path = receipt_path(folder.path(), 7, "ns_300").unwrap();
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let lock = path.with_extension("lock");
    std::fs::write(&lock, b"").unwrap();
    let snapshot = inspect(folder.path(), 7, "ns_300").unwrap();
    assert!(snapshot.has_lock());
    assert!(snapshot.blocked());
    assert!(!snapshot.has_pending());
    snapshot.recheck().unwrap();
    assert!(lock.is_file());
    assert_eq!(std::fs::metadata(lock).unwrap().len(), 0);
    assert!(!path.exists());
}

#[test]
fn pending_and_lock_are_both_retained_without_ownership_claim() {
    let folder = tempfile::tempdir().unwrap();
    let path = write_value(folder.path(), &pending(11324));
    let lock = path.with_extension("lock");
    std::fs::write(&lock, b"python-or-abandoned-owner").unwrap();
    let snapshot = inspect(folder.path(), 7, "ns_300").unwrap();
    assert!(snapshot.has_pending() && snapshot.has_lock() && snapshot.blocked());
    drop(snapshot);
    assert_eq!(std::fs::read(lock).unwrap(), b"python-or-abandoned-owner");
    assert_eq!(
        serde_json::from_slice::<Value>(&std::fs::read(path).unwrap()).unwrap(),
        pending(11324)
    );
}

#[test]
fn malformed_top_level_identity_version_and_missing_fields_are_refused() {
    let folder = tempfile::tempdir().unwrap();
    let invalid = [
        json!(null),
        json!([]),
        json!({}),
        json!({"version":1,"role":[7,"ns_300"]}),
        json!({"version":true,"role":[7,"ns_300"],"pending":null}),
        json!({"version":2,"role":[7,"ns_300"],"pending":null}),
        json!({"version":1,"role":[true,"ns_300"],"pending":null}),
        json!({"version":1,"role":[8,"ns_300"],"pending":null}),
        json!({"version":1,"role":[7,"ns_301"],"pending":null}),
        json!({"version":1,"role":[7,"ns_300",0],"pending":null}),
        json!({"version":1,"role":[7,"ns_300"],"pending":null,"extra":0}),
    ];
    for value in invalid {
        let path = write_value(folder.path(), &value);
        let before = std::fs::read(&path).unwrap();
        assert_eq!(
            inspect(folder.path(), 7, "ns_300").unwrap_err(),
            Error::Storage
        );
        assert_eq!(std::fs::read(path).unwrap(), before);
    }
}

#[test]
fn malformed_pending_fields_and_native_bounds_are_refused() {
    let folder = tempfile::tempdir().unwrap();
    for (field, value) in [
        ("command", json!(11322)),
        ("command", json!(true)),
        ("day", json!(-1)),
        ("day", json!(false)),
        ("day", json!("20760")),
        ("tower", json!(0)),
        ("tower", json!(4294967296u64)),
        ("count", json!(6)),
        ("count", json!(true)),
        ("buy_count", json!(4)),
        ("buy_count", json!(1.0)),
    ] {
        let mut raw = pending(11321);
        raw["pending"][field] = value;
        let path = write_value(folder.path(), &raw);
        let before = std::fs::read(&path).unwrap();
        assert_eq!(
            inspect(folder.path(), 7, "ns_300").unwrap_err(),
            Error::Storage,
            "{field}"
        );
        assert_eq!(std::fs::read(path).unwrap(), before);
    }
    for field in ["command", "day", "tower", "count", "buy_count"] {
        let mut raw = pending(11324);
        raw["pending"].as_object_mut().unwrap().remove(field);
        write_value(folder.path(), &raw);
        assert_eq!(
            inspect(folder.path(), 7, "ns_300").unwrap_err(),
            Error::Storage
        );
    }
    let mut extra = pending(11324);
    extra["pending"]["unknown"] = json!(0);
    write_value(folder.path(), &extra);
    assert_eq!(
        inspect(folder.path(), 7, "ns_300").unwrap_err(),
        Error::Storage
    );
}

#[test]
fn duplicate_json_fields_trailing_content_and_truncation_are_refused() {
    let folder = tempfile::tempdir().unwrap();
    let invalid: &[&[u8]] = &[
        br#"{"version":1,"version":1,"role":[7,"ns_300"],"pending":null}"#,
        br#"{"version":1,"role":[7,"ns_300"],"pending":null,"pending":null}"#,
        br#"{"version":1,"role":[7,"ns_300"],"pending":{"command":11324,"day":1,"tower":1,"count":1,"count":1,"buy_count":0}}"#,
        br#"{"version":1,"role":[7,"ns_300"],"pending":null}{}"#,
        br#"{"version":1,"role":[7,"ns_300"],"pending":"#,
        b"\xef\xbb\xbf{\"version\":1,\"role\":[7,\"ns_300\"],\"pending\":null}",
    ];
    for raw in invalid {
        let path = write_raw(folder.path(), raw);
        assert_eq!(
            inspect(folder.path(), 7, "ns_300").unwrap_err(),
            Error::Storage
        );
        assert_eq!(std::fs::read(path).unwrap(), *raw);
    }
}

#[test]
fn oversized_receipt_is_never_replaced_or_truncated() {
    let folder = tempfile::tempdir().unwrap();
    let raw = vec![b' '; MAX_RECEIPT as usize + 1];
    let path = write_raw(folder.path(), &raw);
    assert_eq!(
        inspect(folder.path(), 7, "ns_300").unwrap_err(),
        Error::Storage
    );
    assert_eq!(std::fs::read(path).unwrap(), raw);
}

#[test]
fn changed_receipt_bytes_are_refused_even_when_json_semantics_are_unchanged() {
    let folder = tempfile::tempdir().unwrap();
    let path = write_value(folder.path(), &clear());
    let snapshot = inspect(folder.path(), 7, "ns_300").unwrap();
    std::fs::write(
        path,
        b"{\"role\":[7,\"ns_300\"],\"version\":1,\"pending\":null}\n",
    )
    .unwrap();
    assert_eq!(snapshot.recheck(), Err(Error::Changed));
}

#[test]
fn added_removed_and_new_pending_receipts_invalidate_the_original_snapshot() {
    let folder = tempfile::tempdir().unwrap();
    let missing = inspect(folder.path(), 7, "ns_300").unwrap();
    let path = write_value(folder.path(), &clear());
    assert_eq!(missing.recheck(), Err(Error::Changed));
    let clear_snapshot = inspect(folder.path(), 7, "ns_300").unwrap();
    std::fs::remove_file(&path).unwrap();
    assert_eq!(clear_snapshot.recheck(), Err(Error::Changed));
    write_value(folder.path(), &clear());
    let original = inspect(folder.path(), 7, "ns_300").unwrap();
    write_value(folder.path(), &pending(11321));
    assert_eq!(original.recheck(), Err(Error::Changed));
}

#[test]
fn appearing_and_disappearing_old_locks_invalidate_original_observation() {
    let folder = tempfile::tempdir().unwrap();
    let path = write_value(folder.path(), &clear());
    let lock = path.with_extension("lock");
    let original = inspect(folder.path(), 7, "ns_300").unwrap();
    std::fs::write(&lock, b"owner").unwrap();
    assert_eq!(original.recheck(), Err(Error::Changed));
    let locked = inspect(folder.path(), 7, "ns_300").unwrap();
    std::fs::remove_file(lock).unwrap();
    assert_eq!(locked.recheck(), Err(Error::Changed));
}

#[test]
fn foreign_roles_receipts_are_not_used_or_modified() {
    let folder = tempfile::tempdir().unwrap();
    let path = write_value(folder.path(), &pending(11324));
    let before = std::fs::read(&path).unwrap();
    let other = inspect(folder.path(), 8, "ns_300").unwrap();
    assert!(!other.blocked());
    assert_eq!(std::fs::read(path).unwrap(), before);
    assert!(!receipt_path(folder.path(), 8, "ns_300").unwrap().exists());
}

#[cfg(windows)]
#[test]
fn redirected_receipt_directory_is_refused_without_touching_target() {
    let folder = tempfile::tempdir().unwrap();
    let target = tempfile::tempdir().unwrap();
    let original = write_value(target.path(), &pending(11324));
    let raw = std::fs::read(&original).unwrap();
    let link = folder.path().join("tower_receipts");
    let output = std::process::Command::new("cmd.exe")
        .args(["/d", "/c", "mklink", "/j"])
        .arg(&link)
        .arg(original.parent().unwrap())
        .output()
        .unwrap();
    assert!(output.status.success());
    assert_eq!(
        inspect(folder.path(), 7, "ns_300").unwrap_err(),
        Error::Path
    );
    assert_eq!(std::fs::read(original).unwrap(), raw);
}
