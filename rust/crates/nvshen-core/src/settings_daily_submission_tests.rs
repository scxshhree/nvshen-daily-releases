use super::*;
use serde_json::json;

#[test]
fn original_hidden_and_unknown_values_survive_execution_view_and_reopen_without_writes() {
    let source = tempfile::tempdir().unwrap();
    let target = tempfile::tempdir().unwrap();
    let row = json!({
        "only_ready":false,"stop_at":0,"dry_run":true,
        "claim_chest":false,"future":{"value":[false,0]}
    });
    let raw = serde_json::to_vec(&json!({"dailytask":row})).unwrap();
    let legacy_path = source.path().join("task_params.json");
    std::fs::write(&legacy_path, &raw).unwrap();
    let store = Store::new(target.path().join("settings.protected"));
    let saved = store.import_folder(None, source.path()).unwrap();
    let protected = std::fs::read(&store.path).unwrap();
    for _ in 0..2 {
        let original = store
            .daily_submission_original(saved.revision.as_deref())
            .unwrap();
        let (snapshot, origin, _) = store
            .execution_admission(saved.revision.as_deref())
            .unwrap()
            .into_parts();
        assert_eq!(snapshot.params["dailytask"], row);
        assert_eq!(original.row, row);
        assert_eq!(original.revision, saved.revision);
        assert_eq!(original.source, origin);
        assert_eq!(origin, Some(source.path().canonicalize().unwrap()));
        assert_eq!(std::fs::read(&legacy_path).unwrap(), raw);
        assert_eq!(std::fs::read(&store.path).unwrap(), protected);
    }
    let changed = store
        .save_task(
            saved.revision.as_deref(),
            "dailytask",
            json!({"stop_at":120}),
        )
        .unwrap();
    let original = store
        .daily_submission_original(changed.revision.as_deref())
        .unwrap();
    assert_eq!(original.row["dry_run"], true);
    assert_eq!(original.row["only_ready"], false);
    assert_eq!(original.row["future"], row["future"]);
    assert_eq!(original.row["stop_at"], 120);
    assert!(store
        .daily_submission_original(saved.revision.as_deref())
        .is_err());
}

#[test]
fn selected_invalid_hidden_row_is_not_replaced_by_filtered_defaults() {
    for invalid in [
        json!({"dry_run":"false"}),
        json!({"only_ready":1}),
        json!({"stop_at":-1}),
        Value::Null,
    ] {
        let source = tempfile::tempdir().unwrap();
        let target = tempfile::tempdir().unwrap();
        let raw = serde_json::to_vec(&json!({"dailytask":invalid})).unwrap();
        std::fs::write(source.path().join("task_params.json"), &raw).unwrap();
        let store = Store::new(target.path().join("settings.protected"));
        let saved = store.import_folder(None, source.path()).unwrap();
        let protected = std::fs::read(&store.path).unwrap();
        let (snapshot, _, _) = store
            .execution_admission(saved.revision.as_deref())
            .unwrap()
            .into_parts();
        assert_eq!(snapshot.params["dailytask"], invalid);
        assert!(crate::tasks::RewardOptions::from_saved(
            "dailytask",
            &snapshot.params["dailytask"],
        )
        .is_err());
        assert!(store
            .daily_submission_original(saved.revision.as_deref())
            .is_err());
        assert_eq!(std::fs::read(&store.path).unwrap(), protected);
        assert_eq!(
            std::fs::read(source.path().join("task_params.json")).unwrap(),
            raw
        );
    }
}

#[test]
fn physically_missing_original_row_is_not_automatically_enabled() {
    let target = tempfile::tempdir().unwrap();
    let store = Store::new(target.path().join("settings.protected"));
    let saved = store
        .update(None, |document| {
            document.params.remove("dailytask");
            Ok(())
        })
        .unwrap();
    let (snapshot, _, _) = store
        .execution_admission(saved.revision.as_deref())
        .unwrap()
        .into_parts();
    assert!(!snapshot.params.contains_key("dailytask"));
    assert!(store
        .daily_submission_original(saved.revision.as_deref())
        .is_err());
}
