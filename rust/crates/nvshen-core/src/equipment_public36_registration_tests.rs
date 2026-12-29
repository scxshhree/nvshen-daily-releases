use crate::{equipment_daily_selected::Options, plan, status, tasks};
use serde_json::{json, Value};

const ORIGINAL: [&str; 35] = [
    "resources",
    "sign",
    "mail",
    "dailygift",
    "online",
    "goldtouch",
    "mainquest",
    "feat",
    "7day",
    "yueka",
    "actbox",
    "fund",
    "vipgift",
    "gapscan",
    "bag",
    "friendenergy",
    "dramabox",
    "hallows",
    "shops",
    "hangji",
    "lucky",
    "eliteclaim",
    "actdaily",
    "actchest",
    "7goal",
    "7goallev",
    "vediolike",
    "pvp",
    "homepet",
    "ts",
    "festival",
    "orderact",
    "giftcode",
    "donate",
    "tower",
];

#[test]
fn public_equipment_appends_only_its_canonical_key_after_all_original35() {
    let expected: Vec<_> = ORIGINAL
        .into_iter()
        .chain(["equipmake", "dailytask", "date", "fastcombat", "battlepass", "dispatch", "stonedun", "arena", "usegift", "guildboss", "guildbox", "crossarena", "interstellar", "labyrinth", "crossladder", "stargodup", "wish", "trial", "training", "exchange", "mallbuy", "mallbuy_daily", "arenateam", "arenamany", "practise", "primus", "heaven", "element", "bossrealm", "helper", "blackshop", "guildsecret", "gemrealm", "elitematch"])
        .collect();
    let core = status().unwrap();
    assert_eq!(&tasks::ENABLED[..expected.len()], expected);
    assert_eq!(&core.executable_task_keys[..expected.len()], expected);
    assert_eq!(core.executable_tasks,97);
    assert_eq!(core.tasks, 97);
    let catalog = crate::tasks().unwrap();
    let equipment = catalog.iter().find(|row| row.key == "equipmake").unwrap();
    assert!(equipment.selected_by_default);
    for keys in [
        vec!["equipmake".into()],
        vec!["mainquest".into(), "equipmake".into(), "resources".into()],
        vec!["tower".into(), "equipmake".into(), "donate".into()],
    ] {
        assert!(plan(&keys).unwrap().runnable);
    }
    for key in ["fx_equip", "fx_guilddonate", "fx_tower"] {
        assert!(!tasks::ENABLED.contains(&key));
        assert!(!catalog.iter().any(|row| row.key == key));
        assert!(plan(&["equipmake".into(), key.into()]).is_err());
    }
    assert!(catalog.iter().any(|row| row.key == "recruit"));
    assert!(tasks::ENABLED.contains(&"recruit"));
    assert!(
        plan(&["equipmake".into(), "recruit".into()])
            .unwrap()
            .runnable
    );
    assert!(
        plan(&["equipmake".into(), "dailytask".into(), "resources".into()])
            .unwrap()
            .runnable
    );
    assert!(plan(&["equipmake".into(), "equipmake".into()]).is_err());
    assert!(!crate::receipts::TASKS.contains(&"equipmake"));
}

#[test]
fn public_equipment_keeps_original_preview_zero_false_and_selected_root_values() {
    let contract: Value = serde_json::from_str(crate::settings::CONTRACT).unwrap();
    let defaults: serde_json::Map<String, Value> = contract["params"]["equipmake"]["fields"]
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
    let defaults = Value::Object(defaults);
    assert_eq!(
        defaults,
        json!({"base_id":0,"num":1,"times":1,"dry_run":true})
    );
    let preview = Options::parse(Some(&defaults)).unwrap();
    assert!(preview.dry_run());
    assert!(!preview.disabled());
    assert_eq!(preview.roots(), &[40102, 40202, 40302, 40402]);
    for row in [
        json!({"num":0,"times":1,"base_id":99999,"dry_run":false}),
        json!({"times":0,"num":1,"dry_run":false,"one_key":false}),
    ] {
        let options = Options::parse(Some(&row)).unwrap();
        assert_eq!(options.raw(), Some(&row));
        assert!(options.disabled());
        assert!(options.roots().is_empty());
    }
    let row = json!({
        "base_id":40302,"num":1,"times":1,"dry_run":false,"daily_only":true,
        "one_key":false,"future":{"flag":false,"number":0}
    });
    let options = Options::parse(Some(&row)).unwrap();
    assert_eq!(options.raw(), Some(&row));
    assert_eq!(options.roots(), &[40302]);
    assert!(!options.disabled() && !options.dry_run());
}

#[test]
fn public_equipment_rejects_requested_bulk_non_daily_and_invalid_original_values() {
    for row in [
        Value::Null,
        json!([]),
        json!({"num":2}),
        json!({"times":2}),
        json!({"num":false}),
        json!({"times":"1"}),
        json!({"dry_run":0}),
        json!({"one_key":true}),
        json!({"one_key":"false"}),
        json!({"daily_only":false}),
        json!({"daily_only":null}),
        json!({"base_id":40103}),
        json!({"base_id":-1}),
    ] {
        assert!(Options::parse(Some(&row)).is_err(), "{row}");
    }
    assert!(Options::parse(None).unwrap().dry_run());
    assert!(Options::parse(Some(&json!({}))).unwrap().dry_run());
}

#[cfg(windows)]
#[test]
fn public_equipment_requires_the_same_saved_selection_revision_and_imported_source() {
    use crate::{settings::Store, tasks::ExecutionAdmission};
    let source = tempfile::tempdir().unwrap();
    let destination = tempfile::tempdir().unwrap();
    let raw = br#"{"equipmake":{"dry_run":false,"daily_only":true,"one_key":false}}"#;
    std::fs::write(source.path().join("task_params.json"), raw).unwrap();
    let store = Store::new(destination.path().join("settings.protected"));
    let saved = store.import_folder(None, source.path()).unwrap();
    let original = ExecutionAdmission::load(
        &store,
        saved.revision.as_deref(),
        &destination.path().join("free-rewards-v1.sqlite3"),
    )
    .unwrap();
    let selected = original.select(&["equipmake".into()]).unwrap();
    assert!(!original
        .server_selected_equipment_daily_options(&selected)
        .unwrap()
        .dry_run());
    let foreign = ExecutionAdmission::load(
        &store,
        saved.revision.as_deref(),
        &destination.path().join("free-rewards-v1.sqlite3"),
    )
    .unwrap();
    let foreign_selection = foreign.select(&["equipmake".into()]).unwrap();
    assert!(original
        .server_selected_equipment_daily_options(&foreign_selection)
        .is_err());
    assert!(foreign
        .server_selected_equipment_daily_options(&selected)
        .is_err());
    let before = std::fs::read(destination.path().join("settings.protected")).unwrap();
    std::fs::write(source.path().join("task_params.json"), b"{}").unwrap();
    assert!(original
        .server_selected_equipment_daily_options(&selected)
        .is_err());
    assert_eq!(
        std::fs::read(destination.path().join("settings.protected")).unwrap(),
        before
    );
    assert!(!source.path().join("diamond_spending.sqlite3").exists());
}
