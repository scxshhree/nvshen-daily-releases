#![cfg(windows)]
use super::*;
#[test]
fn protected_original_hidden_tiers_and_unknown_keys_survive_without_gui_projection() {
    let source = tempfile::tempdir().unwrap();
    let output = tempfile::tempdir().unwrap();
    let row = json!({"date":{"times":0,"tiers":[],"dry_run":true,"opaque":{"future":1}}});
    fs::write(
        source.path().join("task_params.json"),
        serde_json::to_vec(&row).unwrap(),
    )
    .unwrap();
    let store = Store::new(output.path().join("settings.protected"));
    let saved = store.import_folder(None, source.path()).unwrap();
    let original = Original::capture(
        &store,
        saved.revision.as_deref(),
        Some(&source.path().canonicalize().unwrap()),
    )
    .unwrap();
    assert!(original.plan().dry && original.plan().tiers.is_empty());
    assert_eq!(original.row, row.get("date").cloned());
    original.recheck().unwrap();
}
#[test]
fn protected_date_source_bytes_and_revision_changes_invalidate_original_admission() {
    for fault in ["source", "settings"] {
        let source = tempfile::tempdir().unwrap();
        let output = tempfile::tempdir().unwrap();
        let path = source.path().join("task_params.json");
        fs::write(&path, br#"{"date":{"times":1,"dry_run":false}}"#).unwrap();
        let store = Store::new(output.path().join("settings.protected"));
        let saved = store.import_folder(None, source.path()).unwrap();
        let original = Original::capture(
            &store,
            saved.revision.as_deref(),
            Some(&source.path().canonicalize().unwrap()),
        )
        .unwrap();
        if fault == "source" {
            let mut bytes = fs::read(&path).unwrap();
            bytes.push(b' ');
            fs::write(&path, bytes).unwrap();
        } else {
            store
                .save_task(
                    saved.revision.as_deref(),
                    "date",
                    json!({"times":0,"dry_run":true}),
                )
                .unwrap();
        }
        assert!(original.recheck().is_err());
    }
}
