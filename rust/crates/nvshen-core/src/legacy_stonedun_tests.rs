use super::*;

fn identity() -> String {
    crate::spending::identity("stonedun-fixture", "gjx", 7, "ns_300").unwrap()
}

fn receipt() -> Value {
    json!({"schema":1,"role":[7,"ns_300"],"pending":null,"confirmed":[]})
}

fn state(used: u8) -> Value {
    json!({
        "list":[
            {"type":1,"day_num":0},{"type":2,"day_num":1},
            {"type":3,"day_num":0},{"type":4,"day_num":2},
            {"type":5,"day_num":0},{"type":6,"day_num":used}
        ],
        "pass_list":[{"id":101},{"id":609}]
    })
}

fn confirmed(used: u8) -> Value {
    json!({
        "day":20759,"target":609,"cost":100,
        "before":state(used),"after":state(used + 1)
    })
}

fn caretaker() -> Value {
    json!({"schema":1,"enabled":false,"roles":{
        (identity()):{
            "daily_state":"done","daily_blocked":{},
            "daily_finalization_blocked":false
        }
    }})
}

fn validate(value: &Value) -> Result<usize> {
    validate_receipt(&serde_json::to_vec(value).unwrap(), 7, "ns_300")
}

#[test]
fn original_python_role_hash_keeps_default_spaces_ascii_del_and_surrogates() {
    for (server, encoded) in [
        ("ns_300", r#"[7, "ns_300"]"#),
        ("a\"b\\c/", r#"[7, "a\"b\\c/"]"#),
        ("n\n\t\r\u{8}\u{c}", r#"[7, "n\n\t\r\b\f"]"#),
        ("ns_\u{4e2d}\u{1f642}", r#"[7, "ns_\u4e2d\ud83d\ude42"]"#),
        ("\u{7f}\u{2028}", r#"[7, "\u007f\u2028"]"#),
    ] {
        assert_eq!(python_role_json(7, server).unwrap(), encoded);
        assert_eq!(
            receipt_key(7, server).unwrap(),
            format!("{:x}", Sha256::digest(encoded.as_bytes()))
        );
    }
    assert_ne!(receipt_key(7, "ns_300").unwrap(), identity());
    for (rid, server) in [(0, "ns_300"), (7, ""), (7, "ns_\0")] {
        assert!(receipt_key(rid, server).is_err());
    }
    assert!(receipt_key(7, &"s".repeat(4097)).is_err());
}

#[test]
fn original_empty_receipt_and_actual_paid_confirmations_have_distinct_counts() {
    assert_eq!(validate(&receipt()).unwrap(), 0);
    let mut value = receipt();
    value["confirmed"] = json!([confirmed(2), confirmed(3), confirmed(8)]);
    assert_eq!(validate(&value).unwrap(), 3);
    let raw = serde_json::to_vec(&value).unwrap();
    assert_eq!(validate_receipt(&raw, 7, "ns_300").unwrap(), 3);
    assert_eq!(serde_json::to_vec(&value).unwrap(), raw);
}

#[test]
fn all_non_null_pending_shapes_block_instead_of_becoming_empty() {
    for pending in [
        json!({}),
        json!([]),
        json!(false),
        json!(0),
        json!(""),
        json!({
            "day":1,"before":state(2),"target":609,"cost":100,"gold":10000
        }),
    ] {
        let mut value = receipt();
        value["pending"] = pending;
        assert!(validate(&value).is_err());
    }
}

#[test]
fn required_fields_and_original_role_schema_and_types_cannot_be_defaulted() {
    for field in ["schema", "role", "pending", "confirmed"] {
        let mut value = receipt();
        value.as_object_mut().unwrap().remove(field);
        assert!(validate(&value).is_err(), "{field}");
    }
    for (field, invalid) in [
        ("schema", json!(2)),
        ("schema", json!(true)),
        ("role", json!([8, "ns_300"])),
        ("role", json!([7, "ns_301"])),
        ("role", json!([7.0, "ns_300"])),
        ("role", json!({"rid":7,"srv_id":"ns_300"})),
        ("confirmed", json!({})),
        ("confirmed", json!(null)),
        ("confirmed", json!([null])),
    ] {
        let mut value = receipt();
        value[field] = invalid;
        assert!(validate(&value).is_err(), "{field}");
    }
}

#[test]
fn duplicate_authority_at_every_depth_and_corrupt_or_trailing_json_refuse() {
    let mut value = receipt();
    value["confirmed"] = json!([confirmed(2)]);
    let ordinary = serde_json::to_string(&value).unwrap();
    let duplicate_state = ordinary.replacen("\"day_num\":0", "\"day_num\":0,\"day_num\":0", 1);
    let duplicate_unknown = ordinary.replacen(
        "\"cost\":100",
        "\"cost\":100,\"future\":{\"x\":1,\"x\":2}",
        1,
    );
    for raw in [
        r#"{"schema":1,"role":[7,"ns_300"],"pending":null,"pending":{},"confirmed":[]}"#,
        r#"{"schema":1,"schema":1,"role":[7,"ns_300"],"pending":null,"confirmed":[]}"#,
        r#"{"schema":1,"role":[7,"ns_300"],"pending":null,"confirmed":[]} extra"#,
        r#"{"schema":1,"role":[7,"ns_300"],"pending":null,"confirmed":["#,
        "[]",
        "",
        duplicate_state.as_str(),
        duplicate_unknown.as_str(),
    ] {
        assert!(validate_receipt(raw.as_bytes(), 7, "ns_300").is_err());
    }
    let mut bom = vec![0xef, 0xbb, 0xbf];
    bom.extend_from_slice(&serde_json::to_vec(&receipt()).unwrap());
    assert!(validate_receipt(&bom, 7, "ns_300").is_err());
    assert!(validate_receipt(&[0xff], 7, "ns_300").is_err());
}

#[test]
fn original_confirmed_rows_require_integer_service_day_and_exact_paid_sweep_transition() {
    for fault in [
        "date-string", "negative-day", "float-day", "missing-day", "cost",
        "ordinary-target", "unknown-target", "free", "over-limit",
        "missing-star", "unpassed-target", "unchanged", "extra-count",
        "new-pass", "unknown-change",
    ] {
        let mut value = receipt();
        let mut row = confirmed(2);
        match fault {
            "date-string" => row["day"] = json!("2026-11-10"),
            "negative-day" => row["day"] = json!(-1),
            "float-day" => row["day"] = json!(20759.0),
            "missing-day" => {
                row.as_object_mut().unwrap().remove("day");
            }
            "cost" => row["cost"] = json!(50),
            "ordinary-target" => row["target"] = json!(101),
            "unknown-target" => row["target"] = json!(610),
            "free" => {
                row["before"] = state(1);
                row["after"] = state(2);
            }
            "over-limit" => {
                row["before"] = state(9);
                row["after"] = state(10);
            }
            "missing-star" => {
                row["before"]["list"].as_array_mut().unwrap().pop();
                row["after"]["list"].as_array_mut().unwrap().pop();
            }
            "unpassed-target" => {
                row["before"]["pass_list"] = json!([{"id":101}]);
                row["after"]["pass_list"] = json!([{"id":101}]);
            }
            "unchanged" => row["after"] = row["before"].clone(),
            "extra-count" => row["after"]["list"][0]["day_num"] = json!(1),
            "new-pass" => {
                row["before"]["pass_list"] = json!([{"id":609}]);
            }
            _ => {
                row["before"]["future"] = json!({"x":1});
                row["after"]["future"] = json!({"x":2});
            }
        }
        value["confirmed"] = json!([row]);
        assert!(validate(&value).is_err(), "{fault}");
    }
}

#[test]
fn normalized_old_state_refuses_unknown_duplicate_unsorted_and_wrong_type_rows() {
    for fault in [
        "duplicate-kind", "unsorted-kind", "kind-zero", "kind-seven",
        "boolean-count", "too-many-attempts", "duplicate-stage", "unsorted-stage",
        "unknown-stage", "list-object", "pass-null", "missing-count",
    ] {
        let mut value = state(2);
        match fault {
            "duplicate-kind" => value["list"][1]["type"] = json!(1),
            "unsorted-kind" => value["list"].as_array_mut().unwrap().swap(0, 1),
            "kind-zero" => value["list"][0]["type"] = json!(0),
            "kind-seven" => value["list"][5]["type"] = json!(7),
            "boolean-count" => value["list"][0]["day_num"] = json!(true),
            "too-many-attempts" => value["list"][0]["day_num"] = json!(10),
            "duplicate-stage" => value["pass_list"] = json!([{"id":609},{"id":609}]),
            "unsorted-stage" => value["pass_list"].as_array_mut().unwrap().swap(0, 1),
            "unknown-stage" => value["pass_list"] = json!([{"id":610}]),
            "list-object" => value["list"] = json!({}),
            "pass-null" => value["pass_list"] = json!(null),
            _ => {
                value["list"][0].as_object_mut().unwrap().remove("day_num");
            }
        }
        assert!(validate_state(&value).is_err(), "{fault}");
    }
}

#[test]
fn unknown_original_fields_are_retained_and_not_interpreted_as_native_proof() {
    let mut value = receipt();
    let mut row = confirmed(2);
    row["future-confirmed-field"] = json!({"observation":"keep"});
    for side in ["before", "after"] {
        row[side]["future-state-field"] = json!({"native":"unknown"});
        row[side]["list"][0]["future-row-field"] = json!(17);
    }
    value["future-root-field"] = json!([{"original":"keep"}]);
    value["confirmed"] = json!([row]);
    let raw = serde_json::to_vec_pretty(&value).unwrap();
    let original = raw.clone();
    assert_eq!(validate_receipt(&raw, 7, "ns_300").unwrap(), 1);
    assert_eq!(raw, original);
}

#[test]
fn source_file_recheck_detects_same_stamp_edit_and_same_bytes_replacement() {
    for replacement in [false, true] {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("original.json");
        fs::write(&path, b"{\"x\":1}").unwrap();
        let (fact, _) = SourceFile::capture(&path, 128).unwrap().unwrap();
        if replacement {
            let old = directory.path().join("original.old");
            if fs::rename(&path, &old).is_err() {
                fact.recheck().unwrap();
                continue;
            }
        }
        fs::write(&path, if replacement { b"{\"x\":1}" } else { b"{\"x\":2}" }).unwrap();
        File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_times(fs::FileTimes::new().set_modified(fact.stamp.1))
            .unwrap();
        assert!(fact.recheck().is_err(), "replacement={replacement}");
    }
}

#[test]
fn absent_files_do_not_get_created_and_sparse_oversized_inputs_refuse() {
    let directory = tempfile::tempdir().unwrap();
    let missing = directory.path().join("missing.json");
    assert!(SourceFile::capture(&missing, 128).unwrap().is_none());
    assert!(!missing.exists());
    let oversized = directory.path().join("oversized.json");
    File::create(&oversized).unwrap().set_len(MAX_RECEIPT + 1).unwrap();
    assert!(SourceFile::capture(&oversized, MAX_RECEIPT).is_err());
    assert_eq!(fs::metadata(&oversized).unwrap().len(), MAX_RECEIPT + 1);
}

#[cfg(unix)]
#[test]
fn redirected_directory_receipt_and_missing_ancestor_are_refused() {
    use std::os::unix::fs::symlink;
    let base = tempfile::tempdir().unwrap();
    let source = base.path().join("source");
    let outside = base.path().join("outside");
    fs::create_dir(&source).unwrap();
    fs::create_dir(&outside).unwrap();
    let alias = base.path().join("alias");
    symlink(&source, &alias).unwrap();
    assert!(Directory::capture(&alias).is_err());
    assert!(SourceFile::capture(&alias.join("missing.json"), 128).is_err());
    let external = outside.join("record.json");
    fs::write(&external, serde_json::to_vec(&receipt()).unwrap()).unwrap();
    let path = source.join("record.json");
    symlink(&external, &path).unwrap();
    let original = fs::read(&external).unwrap();
    assert!(SourceFile::capture(&path, MAX_RECEIPT).is_err());
    assert_eq!(fs::read(&external).unwrap(), original);
    assert_eq!(fs::read_dir(&outside).unwrap().count(), 1);
}

#[cfg(windows)]
mod imported {
    use super::*;

    struct Fixture {
        root: tempfile::TempDir,
        source: PathBuf,
        store: crate::settings::Store,
        revision: String,
    }

    impl Fixture {
        fn new() -> Self {
            Self::with_imported_receipt(None)
        }

        fn with_imported_receipt(receipt: Option<&Value>) -> Self {
            let root = tempfile::tempdir().unwrap();
            let source = root.path().join("legacy");
            fs::create_dir(&source).unwrap();
            fs::write(
                source.join("task_params.json"),
                serde_json::to_vec(&json!({"stonedun":{
                    "star_full":true,"clear_free":true,"sweep":true,
                    "do_challenge":true,"max_sweep":6,"dun_id":1,"dry_run":false
                }})).unwrap(),
            ).unwrap();
            if let Some(receipt) = receipt {
                let directory = source.join(RECEIPT_DIRECTORY);
                fs::create_dir(&directory).unwrap();
                let path = directory.join(format!(
                    "{}.json", receipt_key(7, "ns_300").unwrap()
                ));
                fs::write(path, serde_json::to_vec_pretty(receipt).unwrap()).unwrap();
            }
            let store = crate::settings::Store::new(root.path().join("settings.protected"));
            let saved = store.import_folder(None, &source).unwrap();
            Self { root, source, store, revision: saved.revision.unwrap() }
        }

        fn record_path(&self) -> PathBuf {
            self.source.join(RECEIPT_DIRECTORY)
                .join(format!("{}.json", receipt_key(7, "ns_300").unwrap()))
        }

        fn write(&self, value: &Value) -> PathBuf {
            let path = self.record_path();
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, serde_json::to_vec_pretty(value).unwrap()).unwrap();
            path
        }

        fn capture(&self) -> Result<StonedunGuard> {
            StonedunGuard::capture(&self.store, &self.revision, &identity(), 7, "ns_300")
        }
    }

    fn snapshot(folder: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
        fn visit(folder: &Path, base: &Path, values: &mut BTreeMap<PathBuf, Vec<u8>>) {
            for item in fs::read_dir(folder).unwrap() {
                let path = item.unwrap().path();
                let metadata = fs::symlink_metadata(&path).unwrap();
                assert!(!metadata.file_type().is_symlink());
                if metadata.is_dir() {
                    values.insert(path.strip_prefix(base).unwrap().into(), Vec::new());
                    visit(&path, base, values);
                } else {
                    values.insert(path.strip_prefix(base).unwrap().into(), fs::read(&path).unwrap());
                }
            }
        }
        let mut values = BTreeMap::new();
        visit(folder, folder, &mut values);
        values
    }

    #[test]
    fn missing_root_and_missing_record_remain_observations_without_fabricated_admission() {
        for root_present in [false, true] {
            let fixture = Fixture::new();
            if root_present {
                fs::create_dir(fixture.source.join(RECEIPT_DIRECTORY)).unwrap();
            }
            let original = snapshot(fixture.root.path());
            for _ in 0..2 {
                let guard = fixture.capture().unwrap();
                guard.recheck(&identity(), 7, "ns_300").unwrap();
                assert!(guard.check_new_work(&identity(), 7, "ns_300").is_err());
                let evidence = guard.evidence();
                assert_eq!(evidence["receiptRootPresent"], root_present);
                assert_eq!(evidence["receiptPresent"], false);
                assert_eq!(evidence["importTimeReceiptAbsenceProven"], false);
                assert_eq!(evidence["nativeAuthority"], false);
                assert_eq!(evidence["settlesOldPending"], false);
            }
            assert_eq!(snapshot(fixture.root.path()), original);
        }
    }

    #[test]
    fn standalone_default_or_wrong_revision_cannot_supply_an_original_source() {
        let directory = tempfile::tempdir().unwrap();
        let store = crate::settings::Store::new(directory.path().join("settings.protected"));
        assert!(StonedunGuard::capture(&store, "missing", &identity(), 7, "ns_300").is_err());
        assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 0);
        let fixture = Fixture::new();
        assert!(StonedunGuard::capture(
            &fixture.store, "foreign-revision", &identity(), 7, "ns_300"
        ).is_err());
    }

    #[test]
    fn actual_confirmed_and_empty_present_receipts_keep_original_bytes_and_unknown_fields() {
        for paid in [false, true] {
            let fixture = Fixture::new();
            let mut value = receipt();
            value["future"] = json!({"original":"untouched"});
            if paid {
                value["confirmed"] = json!([confirmed(2), confirmed(3)]);
            }
            fixture.write(&value);
            let original = snapshot(fixture.root.path());
            let guard = fixture.capture().unwrap();
            guard.check_new_work(&identity(), 7, "ns_300").unwrap();
            assert_eq!(guard.source(), fixture.source.canonicalize().unwrap());
            let evidence = guard.evidence();
            assert_eq!(evidence["confirmedCount"], if paid { 2 } else { 0 });
            assert!(evidence["receiptSha256"].is_string());
            assert_eq!(evidence["custodyOnly"], true);
            drop(guard);
            assert_eq!(snapshot(fixture.root.path()), original);
            fixture.capture().unwrap();
            assert_eq!(snapshot(fixture.root.path()), original);
        }
    }

    #[test]
    fn old_pending_and_any_original_role_lock_block_reopen_without_repair() {
        for fault in ["pending", "empty-lock", "old-lock", "lock-directory"] {
            let fixture = Fixture::new();
            let mut value = receipt();
            if fault == "pending" {
                value["pending"] = json!({
                    "day":1,"before":state(2),"target":609,"cost":100,"gold":10000
                });
            }
            let path = fixture.write(&value);
            let lock = path.with_extension("lock");
            match fault {
                "empty-lock" => fs::write(&lock, b"").unwrap(),
                "old-lock" => fs::write(&lock, b"old-original-owner").unwrap(),
                "lock-directory" => fs::create_dir(&lock).unwrap(),
                _ => {}
            }
            let original = snapshot(fixture.root.path());
            for _ in 0..2 {
                assert!(fixture.capture().is_err(), "{fault}");
                assert_eq!(snapshot(fixture.root.path()), original);
            }
        }
    }

    #[test]
    fn corrupt_foreign_and_invalid_confirmed_files_refuse_without_rewriting_originals() {
        for fault in ["corrupt", "duplicate", "foreign-role", "foreign-server", "transition"] {
            let fixture = Fixture::new();
            let mut value = receipt();
            match fault {
                "foreign-role" => value["role"] = json!([8, "ns_300"]),
                "foreign-server" => value["role"] = json!([7, "ns_301"]),
                "transition" => {
                    let mut row = confirmed(2);
                    row["after"] = row["before"].clone();
                    value["confirmed"] = json!([row]);
                }
                _ => {}
            }
            let path = fixture.write(&value);
            if fault == "corrupt" {
                fs::write(&path, b"{\"schema\":1,").unwrap();
            } else if fault == "duplicate" {
                fs::write(
                    &path,
                    br#"{"schema":1,"role":[7,"ns_300"],"pending":null,"pending":{},"confirmed":[]}"#,
                ).unwrap();
            }
            let original = snapshot(fixture.root.path());
            for _ in 0..2 {
                assert!(fixture.capture().is_err(), "{fault}");
                assert_eq!(snapshot(fixture.root.path()), original);
            }
        }
    }

    #[test]
    fn actual_caretaker_reserved_blocked_and_stonedun_daily_fences_keep_scope() {
        for fault in [
            "reserved", "blocked", "unknown", "stonedun", "finalization",
            "unrelated", "other-role",
        ] {
            let fixture = Fixture::new();
            fixture.write(&receipt());
            let mut value = caretaker();
            match fault {
                "reserved" | "blocked" | "unknown" => {
                    value["roles"][identity().as_str()]["daily_state"] = json!(fault);
                }
                "stonedun" | "unrelated" => {
                    let task = if fault == "stonedun" { "stonedun" } else { "arena" };
                    value["roles"][identity().as_str()]["daily_blocked"][task] = json!("unknown");
                }
                "finalization" => {
                    value["roles"][identity().as_str()]["daily_finalization_blocked"] = json!(true);
                }
                _ => {
                    value["roles"]["different-role"] = json!({
                        "daily_state":"blocked","daily_blocked":{"stonedun":"unknown"}
                    });
                }
            }
            fs::write(
                fixture.source.join("unattended.json"),
                serde_json::to_vec_pretty(&value).unwrap(),
            ).unwrap();
            let original = snapshot(fixture.root.path());
            for _ in 0..2 {
                let result = fixture.capture();
                if matches!(fault, "unrelated" | "other-role") {
                    result.unwrap().check_new_work(&identity(), 7, "ns_300").unwrap();
                } else {
                    assert!(result.is_err(), "{fault}");
                }
                assert_eq!(snapshot(fixture.root.path()), original);
            }
        }
    }

    #[test]
    fn existing_caretaker_lock_is_read_only_held_and_active_writer_refuses() {
        let fixture = Fixture::new();
        fixture.write(&receipt());
        let path = fixture.source.join("unattended.lock");
        fs::write(&path, b"original-lock-bytes").unwrap();
        let original = snapshot(fixture.root.path());
        let writer = OpenOptions::new().read(true).write(true).open(&path).unwrap();
        FileExt::try_lock_exclusive(&writer).unwrap();
        assert!(fixture.capture().is_err());
        FileExt::unlock(&writer).unwrap();
        let guard = fixture.capture().unwrap();
        assert!(FileExt::try_lock_exclusive(&writer).is_err());
        guard.recheck(&identity(), 7, "ns_300").unwrap();
        drop(guard);
        FileExt::try_lock_exclusive(&writer).unwrap();
        FileExt::unlock(&writer).unwrap();
        assert_eq!(snapshot(fixture.root.path()), original);
    }

    #[test]
    fn later_root_receipt_caretaker_and_lock_creation_invalidate_captured_absence() {
        for created in ["root", "receipt", "caretaker", "caretaker-lock", "role-lock"] {
            let fixture = Fixture::new();
            if created != "root" {
                fs::create_dir(fixture.source.join(RECEIPT_DIRECTORY)).unwrap();
            }
            let guard = fixture.capture().unwrap();
            match created {
                "root" => fs::create_dir(fixture.source.join(RECEIPT_DIRECTORY)).unwrap(),
                "receipt" => {
                    fixture.write(&receipt());
                }
                "caretaker" => fs::write(
                    fixture.source.join("unattended.json"),
                    serde_json::to_vec(&caretaker()).unwrap(),
                ).unwrap(),
                "caretaker-lock" => fs::write(fixture.source.join("unattended.lock"), b"").unwrap(),
                _ => fs::write(fixture.record_path().with_extension("lock"), b"").unwrap(),
            }
            let after_external_change = snapshot(fixture.root.path());
            assert!(guard.recheck(&identity(), 7, "ns_300").is_err(), "{created}");
            drop(guard);
            assert_eq!(snapshot(fixture.root.path()), after_external_change);
        }
    }

    #[test]
    fn source_settings_revision_identity_and_present_receipt_drift_stop_existing_guard() {
        for fault in [
            "source-edit", "source-created", "source-deleted", "revision", "role",
            "server", "account", "receipt-edit", "receipt-deleted", "caretaker-edit",
        ] {
            let fixture = Fixture::new();
            let path = fixture.write(&receipt());
            fs::write(
                fixture.source.join("unattended.json"),
                serde_json::to_vec(&caretaker()).unwrap(),
            ).unwrap();
            let guard = fixture.capture().unwrap();
            match fault {
                "source-edit" => fs::write(fixture.source.join("task_params.json"), b"{} ").unwrap(),
                "source-created" => fs::write(fixture.source.join("gui_state.json"), b"{}").unwrap(),
                "source-deleted" => fs::remove_file(fixture.source.join("task_params.json")).unwrap(),
                "revision" => {
                    fixture.store.save_task(
                        Some(&fixture.revision), "stonedun", json!({"max_sweep":0})
                    ).unwrap();
                }
                "receipt-edit" => {
                    let mut raw = fs::read(&path).unwrap();
                    raw.push(b' ');
                    fs::write(&path, raw).unwrap();
                }
                "receipt-deleted" => fs::remove_file(&path).unwrap(),
                "caretaker-edit" => fs::write(
                    fixture.source.join("unattended.json"),
                    b"{\"schema\":1,\"enabled\":false,\"roles\":{}}",
                ).unwrap(),
                _ => {}
            }
            let after_external_change = snapshot(fixture.root.path());
            let different = crate::spending::identity("different-fixture", "gjx", 7, "ns_300").unwrap();
            let retained_identity = identity();
            let result = guard.recheck(
                if fault == "account" { &different } else { &retained_identity },
                if fault == "role" { 8 } else { 7 },
                if fault == "server" { "ns_301" } else { "ns_300" },
            );
            assert!(result.is_err(), "{fault}");
            drop(guard);
            assert_eq!(snapshot(fixture.root.path()), after_external_change);
        }
    }

    #[test]
    fn reimporting_another_original_folder_cannot_rebind_an_existing_guard() {
        let fixture = Fixture::with_imported_receipt(Some(&receipt()));
        let guard = fixture.capture().unwrap();
        let other = fixture.root.path().join("other-original");
        fs::create_dir(&other).unwrap();
        fs::write(other.join("task_params.json"), b"{}").unwrap();
        fixture.store.import_folder(Some(&fixture.revision), &other).unwrap();
        let after_external_change = snapshot(fixture.root.path());
        assert!(guard.recheck(&identity(), 7, "ns_300").is_err());
        assert!(fixture.capture().is_err());
        drop(guard);
        assert_eq!(snapshot(fixture.root.path()), after_external_change);
    }

    #[test]
    fn held_directory_or_record_identity_cannot_be_transferred_to_same_bytes() {
        for target in ["root", "record", "source"] {
            let fixture = Fixture::new();
            let path = fixture.write(&receipt());
            let guard = fixture.capture().unwrap();
            let target_path = match target {
                "root" => fixture.source.join(RECEIPT_DIRECTORY),
                "record" => path.clone(),
                _ => fixture.source.clone(),
            };
            let old = fixture.root.path().join(format!("{target}-previous"));
            if fs::rename(&target_path, &old).is_err() {
                guard.recheck(&identity(), 7, "ns_300").unwrap();
                continue;
            }
            if target == "record" {
                fs::copy(&old, &target_path).unwrap();
            } else {
                fs::create_dir(&target_path).unwrap();
                if target == "root" {
                    fs::copy(old.join(path.file_name().unwrap()), &path).unwrap();
                } else {
                    fs::copy(old.join("task_params.json"), fixture.source.join("task_params.json")).unwrap();
                    fixture.write(&receipt());
                }
            }
            let after_external_change = snapshot(fixture.root.path());
            assert!(guard.recheck(&identity(), 7, "ns_300").is_err(), "{target}");
            drop(guard);
            assert_eq!(snapshot(fixture.root.path()), after_external_change);
        }
    }

    #[test]
    fn redirected_source_receipt_root_and_missing_child_refuse_without_target_writes() {
        let fixture = Fixture::new();
        let outside = fixture.root.path().join("outside");
        let alias = fixture.root.path().join("source-alias");
        fs::create_dir(&outside).unwrap();
        for (link, target) in [
            (alias.clone(), fixture.source.clone()),
            (fixture.source.join(RECEIPT_DIRECTORY), outside.clone()),
        ] {
            let output = std::process::Command::new("cmd.exe")
                .args(["/d", "/c", "mklink", "/j"])
                .arg(&link).arg(&target).output().unwrap();
            assert!(output.status.success(), "temporary junction setup failed");
        }
        assert!(Directory::capture(&alias).is_err());
        assert!(SourceFile::capture(&alias.join("missing.json"), 128).is_err());
        assert!(fixture.capture().is_err());
        assert_eq!(fs::read_dir(&outside).unwrap().count(), 0);
    }
}
