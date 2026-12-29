use super::*;
use crate::settings::Store;
use serde_json::json;

fn fixture(
    row: serde_json::Value,
) -> (
    tempfile::TempDir,
    tempfile::TempDir,
    Store,
    Option<String>,
    ExecutionAdmission,
) {
    fixture_with_imported_lock(row, false)
}

fn fixture_with_imported_lock(
    row: serde_json::Value,
    seed_original_lock: bool,
) -> (
    tempfile::TempDir,
    tempfile::TempDir,
    Store,
    Option<String>,
    ExecutionAdmission,
) {
    let source = tempfile::tempdir().unwrap();
    let destination = tempfile::tempdir().unwrap();
    if seed_original_lock {
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(source.path().join("unattended.lock"))
            .unwrap();
    }
    std::fs::write(
        source.path().join("task_params.json"),
        serde_json::to_vec(&json!({"dailytask":row})).unwrap(),
    )
    .unwrap();
    let store = Store::new(destination.path().join("settings.protected"));
    let saved = store.import_folder(None, source.path()).unwrap();
    let original = ExecutionAdmission::load(
        &store,
        saved.revision.as_deref(),
        &destination.path().join("free-rewards-v1.sqlite3"),
    )
    .unwrap();
    (source, destination, store, saved.revision, original)
}

fn role() -> Role {
    Role {
        rid: 7,
        server_id: "ns_300".into(),
        name: "Fixture".into(),
        level: 1,
    }
}

#[test]
fn sealed_admission_rechecks_original_revision_source_and_role_without_mutating_rows() {
    let (source, destination, store, revision, original) =
        fixture_with_imported_lock(json!({"only_ready":false,"stop_at":0,"dry_run":false,"future":0}),true);
    let bytes = std::fs::read(destination.path().join("settings.protected")).unwrap();
    let raw = std::fs::read(source.path().join("task_params.json")).unwrap();
    let held = original
        .daily_submission_admission("fixture", "gjx", &role())
        .unwrap();
    assert!(held.recheck_role(7, "ns_300", "Fixture").is_ok());
    for changed in [
        (8, "ns_300", "Fixture"),
        (7, "ns_301", "Fixture"),
        (7, "ns_300", "Other"),
    ] {
        assert!(held.recheck_role(changed.0, changed.1, changed.2).is_err());
    }
    assert_eq!(
        std::fs::read(destination.path().join("settings.protected")).unwrap(),
        bytes
    );
    assert_eq!(
        std::fs::read(source.path().join("task_params.json")).unwrap(),
        raw
    );
    let saved = store
        .save_task(revision.as_deref(), "dailytask", json!({"only_ready":true}))
        .unwrap();
    assert!(held.recheck_role(7, "ns_300", "Fixture").is_err());
    assert!(original
        .daily_submission_admission("fixture", "gjx", &role())
        .is_err());
    let fresh = ExecutionAdmission::load(
        &store,
        saved.revision.as_deref(),
        &destination.path().join("free-rewards-v1.sqlite3"),
    )
    .unwrap();
    assert!(fresh
        .daily_submission_admission("fixture", "gjx", &role())
        .is_ok());
}

#[test]
fn original_legacy_alias_and_old_unknown_are_shared_across_restart_and_new_day() {
    for blocked in ["mainquest", "dailytask", "actdaily"] {
        let (source, _destination, _store, _revision, original) = fixture(json!({}));
        let id = crate::spending::identity("fixture", "gjx", 7, "ns_300").unwrap();
        let raw = serde_json::to_vec(&json!({"schema":1,"enabled":false,"roles":{(id):{
            "daily_state":"done","daily_day":"2020-01-01",
            "daily_blocked":{(blocked):"unknown"}
        }}}))
        .unwrap();
        std::fs::write(source.path().join("unattended.json"), &raw).unwrap();
        for _ in 0..2 {
            assert!(original
                .daily_submission_admission("fixture", "gjx", &role())
                .is_err());
            assert_eq!(
                std::fs::read(source.path().join("unattended.json")).unwrap(),
                raw
            );
        }
    }
    for row in [
        json!({"daily_state":"reserved"}),
        json!({"daily_state":"blocked"}),
        json!({"daily_state":"unknown"}),
        json!({"daily_state":"done","daily_finalization_blocked":true}),
        json!({"daily_state":"done","daily_finalization_blocked":null}),
    ] {
        let (source, _destination, _store, _revision, original) = fixture(json!({}));
        let id = crate::spending::identity("fixture", "gjx", 7, "ns_300").unwrap();
        let raw = serde_json::to_vec(&json!({
            "schema":1,"enabled":false,"roles":{(id):row}
        }))
        .unwrap();
        std::fs::write(source.path().join("unattended.json"), &raw).unwrap();
        for _ in 0..2 {
            assert!(original
                .daily_submission_admission("fixture", "gjx", &role())
                .is_err());
            assert_eq!(
                std::fs::read(source.path().join("unattended.json")).unwrap(),
                raw
            );
        }
    }
}

#[test]
fn original_source_drift_and_unimported_mutation_refuse_without_replacing_rows() {
    let (source, destination, store, revision, original) =
        fixture_with_imported_lock(json!({}), true);
    let held = original
        .daily_submission_admission("fixture", "gjx", &role())
        .unwrap();
    let other = tempfile::tempdir().unwrap();
    std::fs::write(
        other.path().join("task_params.json"),
        br#"{"dailytask":{}}"#,
    )
    .unwrap();
    store
        .import_folder(revision.as_deref(), other.path())
        .unwrap();
    assert!(held.recheck_role(7, "ns_300", "Fixture").is_err());
    assert!(source.path().join("unattended.lock").is_file());
    assert!(!destination.path().join("free-rewards-v1.sqlite3").exists());

    let empty = tempfile::tempdir().unwrap();
    let store = Store::new(empty.path().join("settings.protected"));
    let snapshot = store.snapshot().unwrap();
    let unsaved = ExecutionAdmission::load(
        &store,
        snapshot.revision.as_deref(),
        &empty.path().join("free-rewards-v1.sqlite3"),
    )
    .unwrap();
    assert!(unsaved
        .daily_submission_admission("fixture", "gjx", &role())
        .is_err());
}
