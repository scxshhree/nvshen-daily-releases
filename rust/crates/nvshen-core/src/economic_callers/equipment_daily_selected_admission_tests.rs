use super::*;
use serde_json::{json, Value};

fn load(
    row: Value,
) -> (
    tempfile::TempDir,
    tempfile::TempDir,
    ExecutionAdmission,
    EconomicSelection,
) {
    let source = tempfile::tempdir().unwrap();
    let destination = tempfile::tempdir().unwrap();
    std::fs::write(
        source.path().join("task_params.json"),
        serde_json::to_vec(&json!({"equipmake":row})).unwrap(),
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
    let selected = original.select(&["equipmake".into()]).unwrap();
    (source, destination, original, selected)
}

#[cfg(windows)]
#[test]
fn selected_daily_admission_original_daily_only_false_or_nonboolean_refuses_without_a_ledger() {
    for value in [
        json!(false),
        json!(0),
        json!("true"),
        json!([]),
        json!(null),
    ] {
        let (source, _destination, original, selected) = load(json!({
            "dry_run":false,"daily_only":value,
        }));
        assert!(original
            .server_selected_equipment_daily_options(&selected)
            .is_err());
        assert!(!source.path().join("diamond_spending.sqlite3").exists());
    }
}

#[cfg(windows)]
#[test]
fn selected_daily_admission_default_and_unselected_or_foreign_settings_are_not_mutations() {
    let (source, _destination, original, selected) = load(json!({}));
    assert!(original
        .server_selected_equipment_daily_options(&selected)
        .unwrap()
        .dry_run());
    let unselected = original.select(&["resources".into()]).unwrap();
    assert!(original
        .server_selected_equipment_daily_options(&unselected)
        .is_err());
    let (_other, _other_destination, foreign, foreign_selection) = load(json!({}));
    assert!(original
        .server_selected_equipment_daily_options(&foreign_selection)
        .is_err());
    assert!(foreign
        .server_selected_equipment_daily_options(&selected)
        .is_err());
    assert!(original.select(&["fx_equip".into()]).is_err());
    assert!(!source.path().join("diamond_spending.sqlite3").exists());
}

#[cfg(windows)]
#[test]
fn selected_daily_admission_source_changed_before_load_cannot_be_rebound_to_protected_archive() {
    let (source, destination, original, selected) = load(json!({"dry_run":false}));
    std::fs::write(source.path().join("task_params.json"), b"{}").unwrap();
    assert!(original
        .server_selected_equipment_daily_options(&selected)
        .is_err());
    let store = Store::new(destination.path().join("settings.protected"));
    let revision = store.snapshot().unwrap().revision;
    let reopened = ExecutionAdmission::load(
        &store,
        revision.as_deref(),
        &destination.path().join("free-rewards-v1.sqlite3"),
    )
    .unwrap();
    let selection = reopened.select(&["equipmake".into()]).unwrap();
    assert!(reopened
        .server_selected_equipment_daily_options(&selection)
        .is_err());
    assert!(!source.path().join("diamond_spending.sqlite3").exists());
}

#[cfg(windows)]
#[test]
fn selected_daily_admission_original_zero_and_saved_root_are_preserved_without_public_projection() {
    for row in [
        json!({"num":0,"dry_run":false,"base_id":99999}),
        json!({"times":0,"dry_run":false}),
        json!({"base_id":40302,"daily_only":true}),
    ] {
        let (source, _destination, original, selected) = load(row.clone());
        let options = original
            .server_selected_equipment_daily_options(&selected)
            .unwrap();
        assert_eq!(options.raw(), Some(&row));
        if row.get("num").is_some() || row.get("times").is_some() {
            assert!(options.disabled());
        } else {
            assert_eq!(options.roots(), &[40302]);
        }
        assert!(!source.path().join("diamond_spending.sqlite3").exists());
    }
}
