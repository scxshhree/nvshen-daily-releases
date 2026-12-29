#![cfg(windows)]
use crate::{economic_callers::ExecutionAdmission, settings::Store};
use serde_json::{json, Value};

fn imported(
    row: Value,
) -> (
    tempfile::TempDir,
    tempfile::TempDir,
    Store,
    ExecutionAdmission,
) {
    let source = tempfile::tempdir().unwrap();
    let destination = tempfile::tempdir().unwrap();
    std::fs::write(
        source.path().join("task_params.json"),
        serde_json::to_vec(&json!({"date":row})).unwrap(),
    )
    .unwrap();
    let store = Store::new(destination.path().join("settings.protected"));
    let saved = store.import_folder(None, source.path()).unwrap();
    let admission = ExecutionAdmission::load(
        &store,
        saved.revision.as_deref(),
        &destination.path().join("free-rewards-v1.sqlite3"),
    )
    .unwrap();
    (source, destination, store, admission)
}

#[test]
fn public_date38_appends_canonical_date_after_all_original37_without_enabling_closed_suppliers() {
    let old = [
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
        "equipmake",
        "dailytask",
    ];
    let expected = old
        .into_iter()
        .chain(["date", "fastcombat", "battlepass", "dispatch", "stonedun", "arena", "usegift", "guildboss", "guildbox", "crossarena", "interstellar", "labyrinth", "crossladder", "stargodup", "wish", "trial", "training", "exchange", "mallbuy", "mallbuy_daily", "arenateam", "arenamany", "practise", "primus", "heaven", "element", "bossrealm", "helper", "blackshop", "guildsecret", "gemrealm", "elitematch"])
        .collect::<Vec<_>>();
    let status = crate::status().unwrap();
    assert_eq!(&crate::tasks::ENABLED[..expected.len()], expected);
    assert_eq!(&status.executable_task_keys[..expected.len()], expected);
    assert_eq!(status.executable_tasks,97);
    assert_eq!(status.tasks, 97);
    let catalog = crate::tasks().unwrap();
    assert!(
        !catalog
            .iter()
            .find(|row| row.key == "date")
            .unwrap()
            .selected_by_default
    );
    assert!(
        crate::plan(&["mainquest".into(), "date".into(), "resources".into()])
            .unwrap()
            .runnable
    );
    assert!(
        crate::plan(&["date".into(), "equipmake".into(), "dailytask".into()])
            .unwrap()
            .runnable
    );
    assert!(crate::plan(&["guildbox".into()]).unwrap().runnable);
    for key in ["guildrace", "guildwar"] {
        assert!(crate::tasks::ENABLED.contains(&key));
        assert!(crate::plan(&["date".into(), key.into()]).unwrap().runnable);
    }
    assert!(crate::plan(&["date".into(), "date".into()]).is_err());
    assert!(!crate::receipts::TASKS.contains(&"date"));
    assert!(crate::tasks::RewardOptions::from_saved("date", &json!({"dry_run":false})).is_err());
}

#[test]
fn public_date38_saved_rows_keep_zero_false_empty_disabled_order_and_hidden_fields() {
    for row in [
        json!({"times":0,"skip":false,"dry_run":false}),
        json!({"tiers":[],"dry_run":false}),
        json!({"tiers":[{"plot":103,"times":5,"enabled":false}],"dry_run":false}),
        json!({"partner":0,"dry_run":true,"skip":false,"tiers":[
            {"id":"first","plot":104,"times":1,"dia":200},
            {"id":"zero","plot":103,"times":0},
            {"id":"second","plot":103,"times":2,"dia":200},
        ],"opaque":{"future":1}}),
    ] {
        let (source, destination, store, admission) = imported(row.clone());
        let bytes = std::fs::read(source.path().join("task_params.json")).unwrap();
        let protected = std::fs::read(destination.path().join("settings.protected")).unwrap();
        let plan = admission.hotel_date_options().unwrap();
        let original = crate::settings::hotel_date::Original::capture(
            &store,
            admission.settings_revision(),
            admission.reward_admission().legacy_source.as_deref(),
        )
        .unwrap();
        assert_eq!(original.evidence()["row"], row);
        assert!(!plan.skip);
        if row["tiers"]
            .as_array()
            .is_some_and(|tiers| tiers.len() == 3)
        {
            assert!(plan.dry);
            assert_eq!(plan.requested, 0);
            assert_eq!(
                plan.tiers.iter().map(|tier| tier.plot).collect::<Vec<_>>(),
                [104, 103]
            );
            assert_eq!(
                plan.tiers.iter().map(|tier| tier.times).collect::<Vec<_>>(),
                [1, 2]
            );
            assert_eq!(plan.tiers[0].id, "first");
        } else {
            assert!(plan.tiers.is_empty());
        }
        assert_eq!(
            std::fs::read(source.path().join("task_params.json")).unwrap(),
            bytes
        );
        assert_eq!(
            std::fs::read(destination.path().join("settings.protected")).unwrap(),
            protected
        );
        assert!(!destination.path().join("free-rewards-v1.sqlite3").exists());
        assert!(!source.path().join("diamond_spending.sqlite3").exists());
    }
}

#[test]
fn public_date38_editor_save_reopen_keeps_original_hidden_tiers_and_revision() {
    let row = json!({"times":0,"skip":false,"dry_run":false,
        "tiers":[{"id":"hidden-first","plot":104,"times":1,"dia":200}],"opaque":{"future":7}});
    let (source, destination, store, admission) = imported(row.clone());
    let before = std::fs::read(source.path().join("task_params.json")).unwrap();
    let saved = store
        .save_task(
            admission.settings_revision(),
            "date",
            json!({"times":10,"skip":true,"dry_run":true}),
        )
        .unwrap();
    assert_eq!(saved.params["date"]["times"], 10);
    assert_eq!(saved.params["date"]["skip"], true);
    assert!(admission.hotel_date_options().is_err());
    let reopened = Store::new(destination.path().join("settings.protected"));
    let next = ExecutionAdmission::load(
        &reopened,
        saved.revision.as_deref(),
        &destination.path().join("free-rewards-v1.sqlite3"),
    )
    .unwrap();
    let plan = next.hotel_date_options().unwrap();
    assert!(plan.skip && plan.dry);
    assert_eq!(plan.tiers.len(), 1);
    assert_eq!(plan.tiers[0].id, "hidden-first");
    let original = crate::settings::hotel_date::Original::capture(
        &reopened,
        next.settings_revision(),
        next.reward_admission().legacy_source.as_deref(),
    )
    .unwrap();
    assert_eq!(original.evidence()["row"]["tiers"], row["tiers"]);
    assert_eq!(original.evidence()["row"]["opaque"], row["opaque"]);
    assert_eq!(
        std::fs::read(source.path().join("task_params.json")).unwrap(),
        before
    );
    let zero = reopened
        .save_task(
            saved.revision.as_deref(),
            "date",
            json!({"times":0,"skip":false}),
        )
        .unwrap();
    assert_eq!(zero.params["date"]["times"], 0);
    assert_eq!(zero.params["date"]["skip"], false);
    assert!(reopened
        .save_task(zero.revision.as_deref(), "date", json!({"times":11}))
        .is_err());
    assert!(reopened
        .save_task(zero.revision.as_deref(), "date", json!({"times":true}))
        .is_err());
}

#[test]
fn public_date38_legacy_unknown_and_missing_source_refuse_without_reward_journal_creation() {
    let (source, destination, _store, admission) = imported(json!({"times":1,"dry_run":false}));
    let identity = crate::spending::identity("fixture", "gjx", 7, "ns_300").unwrap();
    let value = serde_json::to_vec(&json!({"schema":1,"enabled":false,"roles":{(&identity):{
        "daily_state":"done","daily_blocked":{"date":"original unresolved date"},
        "daily_finalization_blocked":false,
    }}}))
    .unwrap();
    std::fs::write(source.path().join("unattended.json"), &value).unwrap();
    assert!(admission
        .hotel_date_public_preflight("fixture", "gjx", 7, "ns_300")
        .is_err());
    assert_eq!(
        std::fs::read(source.path().join("unattended.json")).unwrap(),
        value
    );
    assert!(!destination.path().join("free-rewards-v1.sqlite3").exists());
    let absent = tempfile::tempdir().unwrap();
    let store = Store::new(absent.path().join("settings.protected"));
    let saved = store
        .save_task(None, "date", json!({"times":1,"dry_run":false}))
        .unwrap();
    let admission = ExecutionAdmission::load(
        &store,
        saved.revision.as_deref(),
        &absent.path().join("free-rewards-v1.sqlite3"),
    )
    .unwrap();
    assert!(admission.hotel_date_options().is_err());
    assert!(!absent.path().join("free-rewards-v1.sqlite3").exists());
}

#[test]
fn public_date38_malformed_and_stale_original_rows_refuse_without_projected_defaults() {
    for row in [
        Value::Null,
        json!({"times":true}),
        json!({"times":11}),
        json!({"skip":null}),
        json!({"partner":42}),
        json!({"tiers":[{"plot":103,"times":1,"path":[1]}]}),
    ] {
        let (_source, destination, _store, admission) = imported(row);
        assert!(admission.hotel_date_options().is_err());
        assert!(!destination.path().join("free-rewards-v1.sqlite3").exists());
    }
    for drift in ["source", "settings"] {
        let (source, destination, store, admission) = imported(json!({"times":1,"dry_run":false}));
        if drift == "source" {
            let path = source.path().join("task_params.json");
            let mut bytes = std::fs::read(&path).unwrap();
            bytes.push(b' ');
            std::fs::write(path, bytes).unwrap();
        } else {
            store
                .save_task(admission.settings_revision(), "date", json!({"times":0}))
                .unwrap();
        }
        assert!(admission.hotel_date_options().is_err());
        assert!(!destination.path().join("free-rewards-v1.sqlite3").exists());
    }
}
