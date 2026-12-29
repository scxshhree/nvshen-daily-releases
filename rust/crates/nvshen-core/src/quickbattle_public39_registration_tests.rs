use crate::{quickbattle::Options, tasks::RewardOptions};
use serde_json::{json, Value};

#[test]
fn public39_appends_one_real_task_without_changing_original38_order() {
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
        "date",
    ];
    let expected = old
        .into_iter()
        .chain(["fastcombat", "battlepass", "dispatch", "stonedun", "arena", "usegift", "guildboss", "guildbox", "crossarena", "interstellar", "labyrinth", "crossladder", "stargodup", "wish", "trial", "training", "exchange", "mallbuy", "mallbuy_daily", "arenateam", "arenamany", "practise", "primus", "heaven", "element", "bossrealm", "helper", "blackshop", "guildsecret", "gemrealm", "elitematch"])
        .collect::<Vec<_>>();
    assert_eq!(&crate::tasks::ENABLED[..expected.len()], expected);
    let status = crate::status().unwrap();
    assert_eq!(&status.executable_task_keys[..expected.len()], expected);
    assert_eq!(status.executable_tasks,97);
    assert_eq!(status.tasks, 97);
    assert!(
        crate::plan(&["resources".into(), "fastcombat".into(), "date".into()])
            .unwrap()
            .runnable
    );
    assert!(crate::plan(&["fastcombat".into(), "fastcombat".into()]).is_err());
    assert!(crate::plan(&["guildbox".into()]).unwrap().runnable);
    for key in ["guildwar", "guildrace"] {
        assert!(crate::tasks::ENABLED.contains(&key));
        assert!(
            crate::plan(&["fastcombat".into(), key.into()])
                .unwrap()
                .runnable
        );
    }
}

#[test]
fn public_quickbattle_keeps_original_editor_defaults_and_denies_reward_only_authority() {
    let contract: Value =
        serde_json::from_str(include_str!("../../../data/settings-contract.json")).unwrap();
    let fields = contract["params"]["fastcombat"]["fields"]
        .as_array()
        .unwrap();
    let row: serde_json::Map<String, Value> = fields
        .iter()
        .map(|field| {
            (
                field["name"].as_str().unwrap().into(),
                field["default"].clone(),
            )
        })
        .collect();
    let row = Value::Object(row);
    let options = Options::parse(Some(&row)).unwrap();
    assert_eq!(options.times, 5);
    assert!(options.buy_50 && options.stop_on_empty && !options.dry);
    assert!(fields.iter().all(|field| field["name"] != "dry_run"));
    assert!(RewardOptions::from_saved("fastcombat", &row).is_err());
    assert!(!crate::receipts::TASKS.contains(&"fastcombat"));
    assert!(
        crate::tasks()
            .unwrap()
            .iter()
            .find(|task| task.key == "fastcombat")
            .unwrap()
            .selected_by_default
    );
}

#[test]
fn zero_false_and_hidden_preview_do_not_become_default_mutation_options() {
    let options = Options::parse(Some(&json!({
        "times":0,"buy_50":false,"stop_on_empty":false,"dry_run":true,
    })))
    .unwrap();
    assert_eq!(options.times, 0);
    assert!(!options.buy_50 && !options.stop_on_empty);
    assert!(options.dry && !options.writes());
}
