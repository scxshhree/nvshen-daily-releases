use super::*;

#[test]
fn original_defaults_are_not_mainquest_editor_defaults() {
    let contract: Value = serde_json::from_str(crate::settings::CONTRACT).unwrap();
    let defaults: serde_json::Map<String, Value> = contract["params"]["dailytask"]["fields"]
        .as_array()
        .unwrap()
        .iter()
        .map(|field| {
            (
                field["name"].as_str().unwrap().into(),
                field["default"].clone(),
            )
        })
        .collect();
    let raw = Value::Object(defaults);
    assert_eq!(raw, json!({"only_ready":true,"stop_at":100}));
    let options = Options::from_original(Some(&raw)).unwrap();
    assert_eq!(options.original(), &raw);
    assert!(!options.dry());
    let reward = options.reward_options();
    assert_eq!(reward.maximum, 50);
    assert!(!reward.claim_chest && !reward.dry && reward.enabled);
    assert_eq!(reward.receipt_tasks("dailytask"), vec!["mainquest"]);
    assert_eq!(
        Options::from_original(Some(&json!({}))).unwrap().evidence()["originalStopAt"],
        100
    );
}

#[test]
fn false_zero_and_hidden_dry_never_rewrite_the_original_row_or_enable_chests() {
    for dry in [false, true] {
        let raw = json!({
            "only_ready":false,"stop_at":0,"dry_run":dry,
            "claim_chest":false,"future":{"list":[0,false,null]}
        });
        let copy = raw.clone();
        let options = Options::from_original(Some(&raw)).unwrap();
        let reward = RewardOptions::from_saved("dailytask", &raw).unwrap();
        assert_eq!(raw, copy);
        assert_eq!(options.original(), &copy);
        assert_eq!(options.evidence()["originalOnlyReady"], false);
        assert_eq!(options.evidence()["originalStopAt"], 0);
        assert_eq!(options.evidence()["legacyControlsAffectSubmission"], false);
        assert_eq!(reward.dry, dry);
        assert!(reward.enabled);
        assert_eq!(reward.maximum, 50);
        assert!(!reward.claim_chest);
    }
    let enabled_unknown = json!({"claim_chest":true,"submit":false,"max_claim":0});
    let options = Options::from_original(Some(&enabled_unknown)).unwrap();
    assert_eq!(options.original(), &enabled_unknown);
    assert!(!options.reward_options().claim_chest);
}

#[test]
fn missing_nonobject_and_invalid_known_hidden_values_refuse_without_coercion() {
    assert!(Options::from_original(None).is_err());
    for row in [Value::Null, json!([]), json!(false), json!(1)] {
        assert!(Options::from_original(Some(&row)).is_err());
    }
    for name in ["only_ready", "dry_run"] {
        for bad in [Value::Null, json!(0), json!(1), json!("false"), json!([])] {
            assert!(Options::from_original(Some(&json!({(name):bad}))).is_err());
        }
    }
    for bad in [
        Value::Null,
        json!(-1),
        json!(1000),
        json!(false),
        json!("100"),
        json!(1.5),
    ] {
        assert!(Options::from_original(Some(&json!({"stop_at":bad}))).is_err());
    }
    for stop in [0, 100, 120, 999] {
        assert_eq!(
            Options::from_original(Some(&json!({"stop_at":stop})))
                .unwrap()
                .evidence()["originalStopAt"],
            stop
        );
    }
}

#[test]
fn catalogue_alias_preserves_original_keys_selection_and_canonical_actions() {
    let status = crate::status().unwrap();
    assert_eq!(status.executable_tasks,97);
    assert_eq!(status.executable_task_keys.get(39), Some(&"battlepass"));
    assert_eq!(status.executable_task_keys.get(40), Some(&"dispatch"));
    assert_eq!(status.executable_task_keys.get(41), Some(&"stonedun"));
    assert_eq!(status.executable_task_keys.get(42), Some(&"arena"));
    assert_eq!(status.executable_task_keys.get(43), Some(&"usegift"));
    assert_eq!(status.executable_task_keys.get(44), Some(&"guildboss"));
    assert_eq!(status.executable_task_keys.get(45), Some(&"guildbox"));
    assert_eq!(status.executable_task_keys.get(46), Some(&"crossarena"));
    assert_eq!(status.executable_task_keys.get(47), Some(&"interstellar"));
    assert_eq!(status.executable_task_keys.last(), Some(&"actchain"));
    assert_eq!(status.executable_task_keys.get(36), Some(&"dailytask"));
    let catalogue = crate::tasks().unwrap();
    assert_eq!(catalogue.len(), 97);
    let alias = catalogue.iter().find(|row| row.key == "dailytask").unwrap();
    assert!(alias.selected_by_default);
    assert!(
        crate::plan(&["dailytask".into(), "mainquest".into(), "resources".into()])
            .unwrap()
            .runnable
    );
    assert!(
        crate::plan(&["dailytask".into(), "recruit".into()])
            .unwrap()
            .runnable
    );
    assert!(crate::plan(&["dailytask".into(), "unknown-task".into()]).is_err());
    assert!(crate::plan(&["dailytask".into(), "dailytask".into()]).is_err());
    assert!(!crate::receipts::TASKS.contains(&"dailytask"));
    assert_eq!(
        crate::receipts::FreeAction::DailyTask(90000).task(),
        "mainquest"
    );
}
