use crate::{plan, status, tasks};
use serde_json::{json, Value};

const ORIGINAL: [&str; 34] = [
    "resources", "sign", "mail", "dailygift", "online", "goldtouch", "mainquest", "feat", "7day",
    "yueka", "actbox", "fund", "vipgift", "gapscan", "bag", "friendenergy", "dramabox", "hallows",
    "shops", "hangji", "lucky", "eliteclaim", "actdaily", "actchest", "7goal", "7goallev",
    "vediolike", "pvp", "homepet", "ts", "festival", "orderact", "giftcode", "donate",
];

#[test]
fn tower_public35_registers_only_one_canonical_key_and_preserves_every_original_key() {
    let enabled: Vec<_> = ORIGINAL.into_iter().chain(["tower", "equipmake", "dailytask", "date", "fastcombat", "battlepass", "dispatch", "stonedun", "arena", "usegift", "guildboss", "guildbox", "crossarena", "interstellar", "labyrinth", "crossladder", "stargodup", "wish", "trial", "training", "exchange", "mallbuy", "mallbuy_daily", "arenateam", "arenamany", "practise", "primus", "heaven", "element", "bossrealm", "helper", "blackshop", "guildsecret", "gemrealm", "elitematch"]).collect();
    assert_eq!(&tasks::ENABLED[..enabled.len()], enabled);
    let status = status().unwrap();
    assert_eq!(status.executable_tasks,97);
    assert_eq!(&status.executable_task_keys[..enabled.len()], enabled);
    assert_eq!(status.tasks, 97);
    let catalog = crate::tasks().unwrap();
    let tower = catalog.iter().find(|row| row.key == "tower").unwrap();
    assert!(tower.selected_by_default);
    assert!(plan(&["tower".into()]).unwrap().runnable);
    assert!(plan(&["mainquest".into(), "tower".into(), "resources".into()]).unwrap().runnable);
    assert!(plan(&["tower".into(), "tower".into()]).is_err());
    for key in ["fx_tower", "fx_equip", "fx_guilddonate"] {
        assert!(!tasks::ENABLED.contains(&key));
        assert!(plan(&["tower".into(), key.into()]).map_or(true, |value| !value.runnable));
    }
    assert!(!crate::receipts::TASKS.contains(&"tower"));
}

#[test]
fn tower_public35_keeps_native_caps_and_never_uses_generic_reward_options() {
    let contract: Value =
        serde_json::from_str(include_str!("../../../data/settings-contract.json")).unwrap();
    let fields = contract["params"]["tower"]["fields"].as_array().unwrap();
    let params: serde_json::Map<String, Value> = fields
        .iter()
        .map(|field| {
            (
                field["name"].as_str().unwrap().to_owned(),
                field["default"].clone(),
            )
        })
        .collect();
    let params = Value::Object(params);
    let options = crate::tower::TowerOptions::parse(Some(&params)).unwrap();
    let values = options.saved_values();
    assert_eq!(values["times"], 3);
    assert_eq!(values["max_buy"], 1);
    assert_eq!(values["daily_only"], true);
    assert_eq!(values["sweep_to"], 0);
    assert_eq!(values["dry_run"], false);
    assert_eq!(values["mode"], "sweep");
    for key in ["tower", "fx_tower"] {
        assert!(tasks::RewardOptions::from_saved(key, &params).is_err());
    }
    for (field, value) in [
        ("times", json!(4)),
        ("times", json!(-1)),
        ("times", json!(true)),
        ("max_buy", json!(2)),
        ("max_buy", json!("1")),
        ("mode", json!("challenge")),
    ] {
        let mut invalid = values.clone();
        invalid[field] = value;
        assert!(crate::tower::TowerOptions::parse(Some(&invalid)).is_err());
    }
    let zero = json!({"times":0,"max_buy":1});
    assert!(!crate::tower::TowerOptions::parse(Some(&zero))
        .unwrap()
        .requires_native_queries());
}
