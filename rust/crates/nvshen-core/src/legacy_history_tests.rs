use super::*;
use flate2::{write::GzEncoder, Compression};
use serde_json::json;
use std::io::Write;

fn value(index: usize, success: bool) -> Value {
    json!({
        "schema": 1, "at": format!("2026-11-05T00:00:{index:02}+08:00"),
        "label": format!("Fixture {index}"), "kind": "daily",
        "result": {
            "state": if success { "\u{2705} complete" } else { "pending" },
            "steps": [{"name": "original task", "done": 2, "detail": "original detail"}],
        },
        "logs": ["native result retained"],
    })
}

fn query() -> Query {
    Query {
        limit: 20,
        ..Default::default()
    }
}

fn write(root: &Path, key: &str, value: &Value) {
    let path = root.join(key);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let raw = serde_json::to_vec(value).unwrap();
    if key.ends_with(".gz") {
        let mut gzip = GzEncoder::new(Vec::new(), Compression::default());
        gzip.write_all(&raw).unwrap();
        fs::write(path, gzip.finish().unwrap()).unwrap();
    } else {
        fs::write(path, raw).unwrap();
    }
}

#[test]
fn exact_python_envelope_preserves_details_without_inventing_rust_role_or_task_proofs() {
    let original = value(1, true);
    let raw = serde_json::to_vec(&original).unwrap();
    let record = parse("record.json", &raw).unwrap();
    assert_eq!(record.details, original);
    assert_eq!(record.decoded_sha256, format!("{:X}", Sha256::digest(&raw)));
    assert_eq!(record.summary().label, "Fixture 1");
    assert!(!record.summary().has_issue);
    assert!(record.details.get("role").is_none());
    assert!(record.details.get("generation").is_none());
    assert!(record.details.get("receipt").is_none());
}

#[test]
fn structured_and_text_secrets_are_redacted_at_every_depth_without_hiding_nonsecret_numbers() {
    let mut original = value(1, false);
    original["result"]["PASSWORD"] = json!("never-print");
    original["result"]["nested"] = json!([{"access_token": "never-print", "coin": 50}]);
    original["logs"] = json!([
        "password='never-print' token=never-print; ok",
        "Authorization: Bearer abc.def/ghi= next",
        "{\"sdk_code\":\"never-print\",\"answer\":50}",
        "code=abcdefgh-12345 count=2 code=1",
        "Authorization: Basic opaque-basic-value\r\nPending result",
        "Proxy-Authorization: \"first\\\" second-secret\"\nContinue",
        "Cookie: sid=opaque-cookie-value; key=another-value",
    ]);
    let record = parse("record.json", &serde_json::to_vec(&original).unwrap()).unwrap();
    let serialized = serde_json::to_string(&record).unwrap();
    assert!(!serialized.contains("never-print"));
    assert!(!serialized.contains("abc.def"));
    assert!(!serialized.contains("abcdefgh"));
    assert!(!serialized.contains("opaque-basic-value"));
    assert!(!serialized.contains("second-secret"));
    assert!(!serialized.contains("opaque-cookie-value"));
    assert!(!serialized.contains("another-value"));
    assert!(serialized.contains("Pending result") && serialized.contains("Continue"));
    assert_eq!(record.details["result"]["nested"][0]["coin"], 50);
    assert!(record.details["logs"][3]
        .as_str()
        .unwrap()
        .contains("code=1"));
    assert_eq!(original["result"]["PASSWORD"], "never-print");
}

#[test]
fn malformed_envelopes_time_offsets_and_oversized_sources_are_rejected() {
    for (key, replacement) in [
        ("schema", json!(true)),
        ("schema", json!(2)),
        ("schema", json!(1.0)),
        ("at", json!("2026-11-05T00:00:00")),
        ("at", json!("not-a-date")),
        ("label", json!(7)),
        ("kind", json!(false)),
        ("result", json!([])),
        ("logs", json!({})),
    ] {
        let mut input = value(1, false);
        input[key] = replacement;
        assert_eq!(
            parse("record.json", &serde_json::to_vec(&input).unwrap()).unwrap_err(),
            Error::Record
        );
    }
    for key in ["schema", "at", "label", "kind", "result", "logs"] {
        let mut input = value(1, false);
        input.as_object_mut().unwrap().remove(key);
        assert!(parse("record.json", &serde_json::to_vec(&input).unwrap()).is_err());
    }
    assert!(parse("record.json", b"{\"schema\":NaN}").is_err());
    assert!(parse("record.json", &vec![b' '; MAX_BYTES + 1]).is_err());
}

#[test]
fn only_direct_json_and_archive_gzip_keys_are_allowed() {
    for key in [
        "../record.json",
        "/record.json",
        "C:/record.json",
        "archive/../record.json",
        "archive\\record.json.gz",
        "nested/record.json",
        "record.json.gz",
        "archive/record.json",
        "archive/deeper/record.json.gz",
        ".json",
        "archive/.json.gz",
        "./record.json",
        "archive/./record.json.gz",
        "archive//record.json.gz",
    ] {
        assert!(!valid_key(key), "{key}");
    }
    assert!(valid_key("20261105-fixture.json"));
    assert!(valid_key("archive/20261104-fixture.json.gz"));
}

#[test]
fn ordinary_and_archived_records_have_identical_decoded_details_and_hashes() {
    let folder = tempfile::tempdir().unwrap();
    let original = value(1, true);
    write(folder.path(), "one.json", &original);
    write(folder.path(), "archive/two.json.gz", &original);
    let store = Store::new(folder.path());
    let one = store.read("one.json").unwrap();
    let two = store.read("archive/two.json.gz").unwrap();
    assert_eq!(one.details, two.details);
    assert_eq!(one.decoded_sha256, two.decoded_sha256);
    assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 2);
    assert!(folder.path().join("archive/two.json.gz").exists());
}

#[test]
fn corrupt_truncated_concatenated_and_oversized_gzip_are_not_valid_records() {
    let folder = tempfile::tempdir().unwrap();
    write(folder.path(), "archive/original.json.gz", &value(1, true));
    let bytes = fs::read(folder.path().join("archive/original.json.gz")).unwrap();
    let mut corrupted = bytes.clone();
    let index = corrupted.len() - 8;
    corrupted[index] ^= 1;
    let mut trailing = bytes.clone();
    trailing.extend(b"not-gzip");
    let mut concatenated = bytes.clone();
    concatenated.extend(&bytes);
    for (name, raw) in [
        ("crc", corrupted),
        ("truncated", bytes[..bytes.len() - 3].into()),
        ("trailing", trailing),
        ("two-json", concatenated),
    ] {
        fs::write(folder.path().join(format!("archive/{name}.json.gz")), raw).unwrap();
        assert!(
            Store::new(folder.path())
                .read(&format!("archive/{name}.json.gz"))
                .is_err(),
            "{name}"
        );
    }
    let mut encoder = GzEncoder::new(Vec::new(), Compression::fast());
    encoder.write_all(&vec![b' '; MAX_BYTES + 1]).unwrap();
    fs::write(
        folder.path().join("archive/bomb.json.gz"),
        encoder.finish().unwrap(),
    )
    .unwrap();
    assert_eq!(
        Store::new(folder.path())
            .read("archive/bomb.json.gz")
            .unwrap_err(),
        Error::Record
    );
}

#[test]
fn page_orders_both_sources_by_original_filename_and_resumes_without_faking_total() {
    let folder = tempfile::tempdir().unwrap();
    for (key, index) in [
        ("20261105-03.json", 3),
        ("archive/20261105-02.json.gz", 2),
        ("20261105-01.json", 1),
    ] {
        write(folder.path(), key, &value(index, false));
    }
    let store = Store::new(folder.path());
    let first = store
        .list(
            &Query {
                limit: 2,
                ..query()
            },
            &CancellationToken::new(),
        )
        .unwrap();
    assert_eq!(
        first
            .rows
            .iter()
            .map(|row| row.label.as_str())
            .collect::<Vec<_>>(),
        ["Fixture 3", "Fixture 2"]
    );
    assert_eq!(first.matched, 2);
    assert_eq!(first.next_offset, Some(2));
    assert!(!first.complete);
    let last = store
        .list(
            &Query {
                offset: 2,
                ..query()
            },
            &CancellationToken::new(),
        )
        .unwrap();
    assert_eq!(last.rows.len(), 1);
    assert_eq!(last.rows[0].label, "Fixture 1");
    assert!(last.complete);
    assert_eq!(last.next_offset, None);
}

#[test]
fn query_filters_dates_labels_and_python_success_marker_without_relabeling_pending() {
    let folder = tempfile::tempdir().unwrap();
    for index in 1..=3 {
        write(
            folder.path(),
            &format!("{index}.json"),
            &value(index, index == 2),
        );
    }
    let store = Store::new(folder.path());
    let page = store
        .list(
            &Query {
                label: "fiXTure".into(),
                date_from: "2026-11-05".into(),
                date_to: "2026-11-05".into(),
                issues_only: true,
                ..query()
            },
            &CancellationToken::new(),
        )
        .unwrap();
    assert_eq!(page.rows.len(), 2);
    assert!(page
        .rows
        .iter()
        .all(|row| row.has_issue && row.state == "pending"));
    let none = store
        .list(
            &Query {
                date_from: "2026-11-06".into(),
                ..query()
            },
            &CancellationToken::new(),
        )
        .unwrap();
    assert!(none.rows.is_empty() && none.complete);
}

#[test]
fn unreadable_rows_are_kept_and_scan_budget_has_an_explicit_continuation() {
    let folder = tempfile::tempdir().unwrap();
    for index in 0..12 {
        fs::write(folder.path().join(format!("{index:02}.json")), b"corrupt").unwrap();
    }
    let store = Store::new(folder.path());
    let page = store.list(&query(), &CancellationToken::new()).unwrap();
    assert_eq!(page.scanned, 8);
    assert_eq!(page.rows.len(), 8);
    assert!(!page.complete);
    assert_eq!(page.next_offset, Some(8));
    assert!(page.rows.iter().all(|row| row.has_issue && !row.readable));
    let tail = store
        .list(
            &Query {
                offset: 8,
                ..query()
            },
            &CancellationToken::new(),
        )
        .unwrap();
    assert_eq!(tail.rows.len(), 4);
    assert!(tail.complete);
}

#[test]
fn missing_source_is_empty_and_cancel_or_invalid_query_does_not_create_anything() {
    let folder = tempfile::tempdir().unwrap();
    let missing = folder.path().join("result_history");
    let store = Store::new(&missing);
    let page = store.list(&query(), &CancellationToken::new()).unwrap();
    assert!(page.rows.is_empty() && page.complete);
    let cancelled = CancellationToken::new();
    cancelled.cancel();
    assert_eq!(
        store.list(&query(), &cancelled).unwrap_err(),
        Error::Cancelled
    );
    for invalid in [
        Query {
            limit: 0,
            ..query()
        },
        Query {
            limit: 201,
            ..query()
        },
        Query {
            offset: 100_001,
            ..query()
        },
        Query {
            date_from: "2026-2-01".into(),
            ..query()
        },
        Query {
            date_from: "2026-11-06".into(),
            date_to: "2026-11-05".into(),
            ..query()
        },
    ] {
        assert_eq!(
            store.list(&invalid, &CancellationToken::new()).unwrap_err(),
            Error::Query
        );
    }
    assert!(!missing.exists());
}

#[test]
fn every_read_and_listing_leaves_original_history_and_unrelated_receipts_byte_identical() {
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path().join("result_history");
    write(&root, "one.json", &value(1, true));
    write(&root, "archive/two.json.gz", &value(2, false));
    fs::write(folder.path().join("unknown.lock"), b"original lock").unwrap();
    fs::write(folder.path().join("diamond_spending.sqlite3"), b"not ours").unwrap();
    let inputs = [
        root.join("one.json"),
        root.join("archive/two.json.gz"),
        folder.path().join("unknown.lock"),
        folder.path().join("diamond_spending.sqlite3"),
    ];
    let before: Vec<_> = inputs.iter().map(|path| fs::read(path).unwrap()).collect();
    let store = Store::new(&root);
    let page = store.list(&query(), &CancellationToken::new()).unwrap();
    for row in page.rows {
        store.read(&row.source).unwrap();
    }
    let after: Vec<_> = inputs.iter().map(|path| fs::read(path).unwrap()).collect();
    assert_eq!(before, after);
    assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 3);
}

#[cfg(any(windows, target_os = "android"))]
fn archive_now() -> chrono::DateTime<chrono::Utc> {
    "2026-12-05T00:00:01+08:00"
        .parse::<chrono::DateTime<chrono::FixedOffset>>()
        .unwrap()
        .into()
}

#[cfg(any(windows, target_os = "android"))]
#[test]
fn archive_legacy_history_preserves_original_gzip_bytes_pending_detail_and_other_files() {
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path().join("result_history");
    let mut detail = value(0, false);
    detail["result"]["token"] = json!("original-unchanged");
    let mut raw = serde_json::to_vec_pretty(&detail).unwrap();
    raw.push(b'\n');
    write(&root, "20261105-01.json", &value(1, true));
    fs::write(root.join("20261105-00.json"), &raw).unwrap();
    fs::write(root.join("invalid.json"), b"bad").unwrap();
    fs::write(folder.path().join("diamond_spending.sqlite3"), b"ledger").unwrap();
    fs::write(root.join("pending.lock"), b"lock").unwrap();

    let store = Store::new(&root);
    let before = store.read("20261105-00.json").unwrap();
    let cancelled = CancellationToken::new();
    let results = store.archive_old(archive_now(), &cancelled, || true).unwrap();
    assert_eq!(results, ArchiveReport { archived: 1, skipped: 2 });
    assert!(!root.join("20261105-00.json").exists());
    let moved = root.join("archive/20261105-00.json.gz");
    let mut decoded = Vec::new();
    MultiGzDecoder::new(File::open(&moved).unwrap())
        .read_to_end(&mut decoded)
        .unwrap();
    assert_eq!(decoded, raw);
    let after = store.read("archive/20261105-00.json.gz").unwrap();
    assert_eq!(after.decoded_sha256, before.decoded_sha256);
    assert_eq!(after.details, before.details);
    assert_eq!(after.details["result"]["state"], "pending");
    assert_eq!(after.details["result"]["token"], "[redacted]");
    assert_eq!(after.details["logs"], detail["logs"]);
    assert_eq!(fs::read(root.join("invalid.json")).unwrap(), b"bad");
    assert_eq!(fs::read(root.join("pending.lock")).unwrap(), b"lock");
    assert_eq!(fs::read(folder.path().join("diamond_spending.sqlite3")).unwrap(), b"ledger");
    assert!(root.join("20261105-01.json").exists(), "exact cutoff is retained");
    assert_eq!(fs::read_dir(moved.parent().unwrap()).unwrap().count(), 1);
    assert_eq!(store.archive_old(archive_now(), &cancelled, || true).unwrap().archived, 0);
}

#[cfg(windows)]
#[test]
fn archive_legacy_history_never_overwrites_archive_or_processes_linked_or_busy_source() {
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path().join("result_history");
    write(&root, "archive/collides.json.gz", &value(1, true));
    write(&root, "collides.json", &value(0, false));
    write(&root, "linked.json", &value(0, false));
    write(&root, "busy.json", &value(0, false));
    let alias = folder.path().join("outside.json");
    fs::hard_link(root.join("linked.json"), &alias).unwrap();
    let other_writer = fs::OpenOptions::new().write(true).open(root.join("busy.json")).unwrap();
    let original_archive = fs::read(root.join("archive/collides.json.gz")).unwrap();
    let original_records: Vec<_> = ["collides.json", "linked.json", "busy.json"]
        .map(|key| (key, fs::read(root.join(key)).unwrap()))
        .into();
    let report = Store::new(&root)
        .archive_old(archive_now(), &CancellationToken::new(), || true)
        .unwrap();
    assert_eq!(report, ArchiveReport { archived: 0, skipped: 3 });
    drop(other_writer);
    assert_eq!(fs::read(root.join("archive/collides.json.gz")).unwrap(), original_archive);
    assert_eq!(fs::read_dir(root.join("archive")).unwrap().count(), 1);
    for (key, raw) in original_records {
        assert_eq!(fs::read(root.join(key)).unwrap(), raw);
    }
    assert_eq!(fs::read(&alias).unwrap(), fs::read(root.join("linked.json")).unwrap());
}

#[cfg(any(windows, target_os = "android"))]
#[test]
fn archive_legacy_history_source_change_after_verified_publication_retains_both_copies() {
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path().join("result_history");
    let store = Store::new(&root);
    write(&root, "old.json", &value(0, false));
    let target = root.join("archive/old.json.gz");
    let token = CancellationToken::new();
    assert_eq!(
        store.archive_old(archive_now(), &token, || !target.exists()).unwrap_err(),
        Error::SourceChanged
    );
    assert_eq!(store.read("old.json").unwrap().decoded_sha256,
        store.read("archive/old.json.gz").unwrap().decoded_sha256);
    let token = CancellationToken::new();
    token.cancel();
    assert_eq!(store.archive_old(archive_now(), &token, || true).unwrap_err(), Error::Cancelled);
    assert_eq!(fs::read_dir(&root).unwrap().count(), 2);
}

#[cfg(any(windows, target_os = "android"))]
#[test]
fn archive_legacy_history_does_not_create_a_missing_or_ineligible_history_directory() {
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path().join("result_history");
    let store = Store::new(&root);
    let token = CancellationToken::new();
    assert_eq!(store.archive_old(archive_now(), &token, || true).unwrap(), ArchiveReport::default());
    assert!(!root.exists());
    write(&root, "fresh.json", &value(2, false));
    assert_eq!(store.archive_old(archive_now(), &token, || true).unwrap().archived, 0);
    assert!(!root.join("archive").exists());
}

#[test]
fn full_python39_casefold_export_is_pinned_sorted_complete_and_versioned() {
    let rules = CasefoldRules::from_export(CASEFOLD_EXPORT).unwrap();
    let exported: Value = serde_json::from_str(CASEFOLD_EXPORT).unwrap();
    assert_eq!(
        format!("{:X}", Sha256::digest(CASEFOLD_EXPORT.as_bytes())),
        CASEFOLD_SHA256
    );
    assert_eq!(exported["runtime"]["version"], json!([3, 9, 6]));
    assert_eq!(exported["runtime"]["unicodeDataVersion"], "13.0.0");
    assert_eq!(exported["scalarCount"], 1_112_064);
    assert_eq!(exported["mappingCount"], 1490);
    assert_eq!(exported["maximumExpansion"], 3);
    assert_eq!(rules.mappings.len(), 1490);
    assert!(rules.mappings.windows(2).all(|rows| rows[0].0 < rows[1].0));
    for (scalar, folded) in &rules.mappings {
        assert_eq!(
            rules.apply(&char::from_u32(*scalar).unwrap().to_string()),
            *folded
        );
        assert_eq!(rules.apply(folded), *folded);
    }
    for example in exported["examples"].as_array().unwrap() {
        assert_eq!(
            full_casefold(example["source"].as_str().unwrap()).unwrap(),
            example["folded"].as_str().unwrap()
        );
    }
}

#[test]
fn malformed_casefold_exports_refuse_schema_mapping_order_and_runtime_drift() {
    assert_eq!(
        CasefoldRules::from_export("{}").unwrap_err(),
        Error::Casefold
    );
    let original: Value = serde_json::from_str(CASEFOLD_EXPORT).unwrap();
    for change in [
        "schema",
        "float",
        "unicode",
        "python",
        "dll",
        "authority",
        "exporter",
        "unknown",
        "order",
        "duplicate",
        "surrogate",
        "width",
        "empty",
        "identity",
        "expansion",
        "idempotence",
        "count",
        "example",
        "semantics",
    ] {
        let mut changed = original.clone();
        match change {
            "schema" => changed["schema"] = json!(true),
            "float" => changed["scalarCount"] = json!(1_112_064.0),
            "unicode" => changed["runtime"]["unicodeDataVersion"] = json!("14.0.0"),
            "python" => changed["runtime"]["version"] = json!([3, 11, 0]),
            "dll" => changed["runtime"]["pythonDll"]["sha256"] = json!("wrong"),
            "authority" => changed["authority"]["bytes"] = json!(1),
            "exporter" => changed["exporter"]["path"] = json!("other.py"),
            "unknown" => changed["unexpected"] = json!(1),
            "order" => changed["mappings"].as_array_mut().unwrap().reverse(),
            "duplicate" => changed["mappings"][1][0] = changed["mappings"][0][0].clone(),
            "surrogate" => changed["mappings"][0][0] = json!(0xd800),
            "width" => changed["mappings"][0][0] = json!(u64::MAX),
            "empty" => changed["mappings"][0][1] = json!(""),
            "identity" => changed["mappings"][0][1] = json!("A"),
            "expansion" => changed["mappings"][0][1] = json!("aaaa"),
            "idempotence" => changed["mappings"][0][1] = json!("B"),
            "count" => changed["mappingCount"] = json!(1491),
            "example" => changed["examples"][0]["folded"] = json!("wrong"),
            "semantics" => changed["semantics"]["unmapped"] = json!("rust-lowercase"),
            _ => unreachable!(),
        }
        assert_eq!(
            CasefoldRules::from_document(changed).unwrap_err(),
            Error::Casefold,
            "{change}"
        );
    }
}

#[test]
fn python39_full_casefold_preserves_expansions_sigma_cherokee_and_version_boundary() {
    for (source, expected) in [
        ("Stra\u{df}e", "strasse"),
        ("\u{df}\u{1e9e}", "ssss"),
        ("o\u{fb03}ce", "office"),
        ("\u{3a3}\u{3c3}\u{3c2}", "\u{3c3}\u{3c3}\u{3c3}"),
        ("\u{130}", "i\u{307}"),
        ("\u{13a0}\u{ab70}", "\u{13a0}\u{13a0}"),
        ("\u{10400}", "\u{10428}"),
        ("\u{a7d0}\u{a7d1}", "\u{a7d0}\u{a7d1}"),
        ("\u{e9}", "\u{e9}"),
        ("e\u{301}", "e\u{301}"),
        ("\u{ff21}", "\u{ff41}"),
        ("", ""),
    ] {
        assert_eq!(full_casefold(source).unwrap(), expected, "{source:?}");
    }
    assert_ne!(
        full_casefold("\u{e9}").unwrap(),
        full_casefold("e\u{301}").unwrap()
    );
    assert_ne!(
        full_casefold("\u{a7d0}").unwrap(),
        full_casefold("\u{a7d1}").unwrap()
    );
    assert_eq!(full_casefold("\0\u{10ffff}").unwrap(), "\0\u{10ffff}");
}

#[test]
fn unicode_casefold_filters_fold_query_and_stored_label_without_normalizing() {
    for (label, search, matches) in [
        ("Stra\u{df}e", "STRASSE", true),
        ("STRASSE", "Stra\u{df}e", true),
        ("o\u{fb03}ce", "OFFICE", true),
        ("\u{3a3}\u{3bf}\u{3c2}", "\u{3c3}\u{3bf}\u{3c3}", true),
        ("\u{13a0}", "\u{ab70}", true),
        ("\u{130}", "i\u{307}", true),
        ("\u{10400}", "\u{10428}", true),
        ("\u{a7d0}", "\u{a7d1}", false),
        ("\u{e9}", "e\u{301}", false),
        ("\u{ff21}", "A", false),
    ] {
        let folder = tempfile::tempdir().unwrap();
        let mut original = value(1, false);
        original["label"] = json!(label);
        write(folder.path(), "one.json", &original);
        let store = Store::new(folder.path());
        let page = store
            .list(
                &Query {
                    label: search.into(),
                    ..query()
                },
                &CancellationToken::new(),
            )
            .unwrap();
        assert_eq!(
            page.rows.len(),
            if matches { 1 } else { 0 },
            "{label:?}, {search:?}"
        );
        assert_eq!(page.scanned, 1);
        assert!(page.complete);
        if matches {
            assert_eq!(page.rows[0].label, label);
        }
        assert_eq!(store.read("one.json").unwrap().details["label"], label);
    }
}

#[test]
fn filtered_continuation_uses_source_cursor_without_skipping_or_repeating_matches() {
    let folder = tempfile::tempdir().unwrap();
    for (key, index, label, success, day) in [
        ("20261105-06.json", 6, "noise", false, "2026-11-05"),
        (
            "archive/20261105-05.json.gz",
            5,
            "Stra\u{df}e",
            false,
            "2026-11-05",
        ),
        ("20261105-04.json", 4, "STRASSE", true, "2026-11-05"),
        (
            "archive/20261105-03.json.gz",
            3,
            "Stra\u{df}e",
            false,
            "2026-11-04",
        ),
        ("20261105-02.json", 2, "STRASSE", false, "2026-11-05"),
        (
            "archive/20261105-01.json.gz",
            1,
            "stra\u{df}e",
            false,
            "2026-11-05",
        ),
    ] {
        let mut original = value(index, success);
        original["label"] = json!(label);
        original["at"] = json!(format!("{day}T00:00:{index:02}+08:00"));
        write(folder.path(), key, &original);
    }
    let store = Store::new(folder.path());
    let base = Query {
        limit: 1,
        label: "STRASSE".into(),
        date_from: "2026-11-05".into(),
        date_to: "2026-11-05".into(),
        issues_only: true,
        ..query()
    };
    let first = store.list(&base, &CancellationToken::new()).unwrap();
    assert_eq!(first.rows[0].source, "archive/20261105-05.json.gz");
    assert_eq!(
        (
            first.scanned,
            first.matched,
            first.next_offset,
            first.complete
        ),
        (2, 1, Some(2), false)
    );
    let second = store
        .list(
            &Query {
                offset: first.next_offset.unwrap(),
                ..base.clone()
            },
            &CancellationToken::new(),
        )
        .unwrap();
    assert_eq!(second.rows[0].source, "20261105-02.json");
    assert_eq!(
        (
            second.scanned,
            second.matched,
            second.next_offset,
            second.complete
        ),
        (3, 1, Some(5), false)
    );
    let third = store
        .list(
            &Query {
                offset: second.next_offset.unwrap(),
                ..base
            },
            &CancellationToken::new(),
        )
        .unwrap();
    assert_eq!(third.rows[0].source, "archive/20261105-01.json.gz");
    assert_eq!(
        (
            third.scanned,
            third.matched,
            third.next_offset,
            third.complete
        ),
        (1, 1, None, true)
    );
}

#[test]
fn filtered_empty_budget_page_continues_with_original_source_cursor() {
    let folder = tempfile::tempdir().unwrap();
    for index in 92..=99 {
        fs::write(
            folder.path().join(format!("20261105-{index}.json")),
            b"corrupt",
        )
        .unwrap();
    }
    let mut original = value(1, false);
    original["label"] = json!("Stra\u{df}e");
    write(folder.path(), "archive/20261105-01.json.gz", &original);
    let store = Store::new(folder.path());
    let base = Query {
        label: "STRASSE".into(),
        ..query()
    };
    let empty = store.list(&base, &CancellationToken::new()).unwrap();
    assert!(empty.rows.is_empty());
    assert_eq!(
        (
            empty.scanned,
            empty.matched,
            empty.next_offset,
            empty.complete
        ),
        (8, 0, Some(8), false)
    );
    let tail = store
        .list(
            &Query {
                offset: empty.next_offset.unwrap(),
                ..base
            },
            &CancellationToken::new(),
        )
        .unwrap();
    assert_eq!(tail.rows[0].source, "archive/20261105-01.json.gz");
    assert_eq!(
        (tail.scanned, tail.matched, tail.next_offset, tail.complete),
        (1, 1, None, true)
    );
}
