mod tower_public_tests {
use super::*;
use serde_json::json;

#[test]
fn tower_public_batch_validates_original_options_without_generic_reward_fallback() {
    for row in [
        json!({"times":0}),
        json!({"times":3,"max_buy":0,"daily_only":true,"sweep_to":0,"dry_run":true}),
        crate::transport::tower_sweep_tests::row(),
    ] {
        let (source, destination, _store, _saved, mut plan) =
            imported_request(json!({"tower":row}), 1, Mode::Tasks);
        plan.keys = vec!["resources".into(), "tower".into()];
        let before = std::fs::read(source.path().join("task_params.json")).unwrap();
        assert!(plan.validate().is_ok());
        assert!(!source.path().join("diamond_spending.sqlite3").exists());
        assert!(!source.path().join("tower_receipts").exists());
        assert!(!destination.path().join("free-rewards-v1.sqlite3").exists());
        assert_eq!(std::fs::read(source.path().join("task_params.json")).unwrap(), before);
    }
}

#[test]
fn tower_public_batch_rejects_malformed_raw_rows_aliases_and_duplicates_before_factory() {
    for row in [
        json!(null),
        json!({"times":true}),
        json!({"times":4}),
        json!({"max_buy":2}),
        json!({"mode":"challenge"}),
    ] {
        let (source, destination, _store, _saved, mut plan) =
            imported_request(json!({"tower":row}), 1, Mode::Tasks);
        plan.keys = vec!["resources".into(), "tower".into()];
        rejected_before_factory(plan);
        assert!(!source.path().join("diamond_spending.sqlite3").exists());
        assert!(!source.path().join("tower_receipts").exists());
        assert!(!destination.path().join("free-rewards-v1.sqlite3").exists());
    }
    for keys in [
        vec!["resources".into(), "fx_tower".into()],
        vec!["tower".into(), "tower".into()],
    ] {
        let (_source, _destination, _store, _saved, mut plan) =
            imported_request(json!({"tower":{"times":0}}), 1, Mode::Tasks);
        plan.keys = keys;
        rejected_before_factory(plan);
    }
}
}
