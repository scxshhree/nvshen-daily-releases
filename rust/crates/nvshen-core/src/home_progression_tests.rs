use super::*;
#[test]
fn home_progression_public_catalog_preserves_three_original_defaults_and_typed_only_entry() {
    let rows = crate::tasks().unwrap();
    for (key, name) in [
        ("homeworld", "家園"),
        ("halidom", "徽章"),
        ("yanfu", "閻浮寶樹"),
    ] {
        assert!(crate::tasks::ENABLED.contains(&key));
        assert!(crate::plan(&[key.into()]).unwrap().runnable);
        let row = rows.iter().find(|row| row.key == key).unwrap();
        assert_eq!(row.name, name);
        assert!(!row.selected_by_default);
        assert!(!crate::receipts::TASKS.contains(&key));
        assert!(crate::tasks::RewardOptions::from_saved(key, &json!({})).is_err());
    }
}
#[test]
fn home_progression_current_defaults_and_raw_false_zero_unknown_are_retained() {
    let home = Options::for_task("homeworld", None).unwrap();
    assert!(home.dry && home.claim && home.claim_coin);
    assert!(!home.visit);
    let badge = Options::for_task("halidom", None).unwrap();
    assert!(badge.dry);
    assert!(!badge.energize);
    assert_eq!((badge.maximum, badge.per_id), (20, 6));
    let tree = Options::for_task("yanfu", None).unwrap();
    assert!(!tree.dry);
    assert!(tree.claim);
    assert!(!tree.upgrade);
    assert_eq!((tree.max_claim, tree.max_upgrades), (13, 3));
    for task in ["homeworld", "halidom", "yanfu"] {
        let raw = json!({"dry_run":false,"claim":false,"claim_coin":false,"visit":false,"do":false,"times":0,"per_id":0,"max_claim":0,"upgrade":false,"max_upgrades":0,"future":{"zero":0,"flag":false,"empty":[],"raw":null}});
        let options = Options::for_task(task, Some(&raw)).unwrap();
        assert_eq!(options.saved()["params"], raw);
        assert!(!options.writes());
    }
}
#[test]
fn home_progression_known_invalid_input_refuses_before_any_task_entry() {
    for (task, row) in [
        ("homeworld", json!({"claim":1})),
        ("homeworld", json!(false)),
        ("halidom", json!({"do":1})),
        ("halidom", json!({"times":201})),
        ("halidom", json!({"per_id":51})),
        ("halidom", json!({"unlock":1})),
        ("yanfu", json!({"max_claim":51})),
        ("yanfu", json!({"max_upgrades":51})),
        ("yanfu", json!({"upgrade":1})),
    ] {
        assert!(
            Options::for_task(task, Some(&row)).is_err(),
            "{task}: {row}"
        );
    }
}
#[test]
fn home_progression_compiled_rules_have_all_original_twenty_suit_tiers_and_badge_levels() {
    let rules = rules().unwrap();
    assert_eq!(rules["home_suits"].as_object().unwrap().len(), 20);
    for sid in 1..=5 {
        for (tier, need) in [(1, 3), (2, 6), (3, 10), (4, 16)] {
            let row = &rules["home_suits"][(sid * 100 + tier).to_string()];
            assert_eq!(row["set_id"], sid);
            assert_eq!(row["num"], need);
            assert_eq!(
                costs(&row["rewards"]).unwrap(),
                BTreeMap::from([(3, tier as u64 * 100)])
            );
        }
    }
    for row in rules["badges"].as_object().unwrap().values() {
        assert_eq!(
            row["levels"].as_object().unwrap().len(),
            row["maxLevel"].as_u64().unwrap() as usize
        );
    }
}
#[test]
fn home_progression_badge_and_treasure_states_reject_unknown_duplicate_and_attribute_identity() {
    let badge = json!({"id":1,"lev":1,"exp":0,"step":0,"all_attr":[{"name":1,"val":10}]});
    assert!(validate_page(22200, &json!({"list":[badge.clone()]})).is_ok());
    assert!(validate_page(22200, &json!({"list":[badge.clone(),badge.clone()]})).is_err());
    let mut bad = badge;
    bad["exp"] = json!(u32::MAX);
    assert!(validate_page(22200, &json!({"list":[bad]})).is_err());
    let tree = json!({"id":1001,"lev":1,"star":1,"is_control":0,"attrs":[{"attr_id":1,"attr_val":10}],"eff_times":0,"eff_add":0});
    assert!(validate_page(29604, &json!({"list":[tree.clone()]})).is_ok());
    let mut bad = tree;
    bad["lev"] = json!(11);
    assert!(validate_page(29604, &json!({"list":[bad]})).is_err());
}
#[test]
fn home_progression_suit_uses_collected_count_and_claimed_ids_without_a_status_flag() {
    let page = json!({"list":[{"set_id":1,"reward":[{"id":101}],"collect":[{"bid":1},{"bid":1},{"bid":2}]}]});
    assert_eq!(validate_page(26013, &page).unwrap(), page);
    let bad = json!({"list":[{"set_id":1,"reward":[{"id":201}],"collect":[]}]});
    assert!(validate_page(26013, &bad).is_err());
}
#[cfg(windows)]
#[test]
fn home_progression_real_store_partial_edit_reopen_keeps_raw_unknown_false_zero_and_source_bytes() {
    for task in ["homeworld", "halidom", "yanfu"] {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("legacy");
        std::fs::create_dir(&source).unwrap();
        let raw = json!({(task):{"claim":false,"claim_coin":false,"visit":false,"do":false,"times":0,"per_id":0,"upgrade":false,"max_claim":0,"max_upgrades":0,"dry_run":false,"future":{"zero":0,"flag":false,"empty":[],"raw":null}},"outside":{"keep":true}});
        let bytes = serde_json::to_vec(&raw).unwrap();
        std::fs::write(source.join("task_params.json"), &bytes).unwrap();
        let store = crate::settings::Store::new(root.path().join("settings.protected"));
        let first = store.import_folder(None, &source).unwrap();
        let changed = store
            .save_task(first.revision.as_deref(), task, json!({"dry_run":true}))
            .unwrap();
        assert_eq!(changed.params[task]["future"], raw[task]["future"]);
        for key in ["claim", "claim_coin", "visit", "do", "upgrade"] {
            assert_eq!(changed.params[task][key], false);
        }
        for key in ["times", "per_id", "max_claim", "max_upgrades"] {
            assert_eq!(changed.params[task][key], 0);
        }
        let reopened = crate::settings::Store::new(root.path().join("settings.protected"));
        let latest = reopened.snapshot().unwrap();
        assert_eq!(latest.revision, changed.revision);
        let source = source.canonicalize().unwrap();
        let held = crate::settings::home_progression::Original::capture(
            &reopened,
            latest.revision.as_deref(),
            Some(&source),
        )
        .unwrap();
        assert_eq!(held.options()[task], latest.params[task]);
        held.current().unwrap();
        assert_eq!(
            std::fs::read(source.join("task_params.json")).unwrap(),
            bytes
        );
        assert!(reopened
            .save_task(latest.revision.as_deref(), task, json!({"dry_run":1}))
            .is_err());
        assert_eq!(reopened.snapshot().unwrap().revision, latest.revision);
    }
}
