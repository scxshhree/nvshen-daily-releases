use crate::{battlepass::Options, tasks::RewardOptions};
use serde_json::{json, Value};

#[test]
fn public40_appends_only_canonical_battlepass_to_original39() {
    let original = [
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
        "fastcombat",
    ];
    let expected: Vec<_> = original.into_iter().chain(["battlepass", "dispatch", "stonedun", "arena", "usegift", "guildboss", "guildbox", "crossarena", "interstellar", "labyrinth", "crossladder", "stargodup", "wish", "trial", "training", "exchange", "mallbuy", "mallbuy_daily", "arenateam", "arenamany", "practise", "primus", "heaven", "element", "bossrealm", "helper", "blackshop", "guildsecret", "gemrealm", "elitematch"]).collect();
    let status = crate::status().unwrap();
    assert_eq!(&crate::tasks::ENABLED[..expected.len()], expected);
    assert_eq!(&status.executable_task_keys[..expected.len()], expected);
    assert_eq!(status.executable_tasks,97);
    assert_eq!(status.tasks, 97);
    assert!(
        crate::plan(&["battlepass".into(), "resources".into()])
            .unwrap()
            .runnable
    );
    assert!(crate::plan(&["battlepass".into(), "battlepass".into()]).is_err());
    assert!(crate::plan(&["guildbox".into()]).unwrap().runnable);
    for key in ["guildrace", "guildwar"] {
        assert!(crate::tasks::ENABLED.contains(&key));
        assert!(
            crate::plan(&["battlepass".into(), key.into()])
                .unwrap()
                .runnable
        );
    }
    assert!(!crate::receipts::TASKS.contains(&"battlepass"));
    assert!(RewardOptions::from_saved("battlepass", &json!({"dry_run":false})).is_err());
    assert!(
        crate::tasks()
            .unwrap()
            .iter()
            .find(|task| task.key == "battlepass")
            .unwrap()
            .selected_by_default
    );
}

#[test]
fn public40_editor_has_all_original_fields_and_shared_claim_limit() {
    let contract: Value =
        serde_json::from_str(include_str!("../../../data/settings-contract.json")).unwrap();
    let fields = contract["params"]["battlepass"]["fields"]
        .as_array()
        .unwrap();
    let row: serde_json::Map<String, Value> = fields
        .iter()
        .map(|field| {
            (
                field["name"].as_str().unwrap().to_owned(),
                field["default"].clone(),
            )
        })
        .collect();
    assert_eq!(row.len(), 7);
    assert_eq!(fields.len(), 7);
    let options = Options::parse(Some(&Value::Object(row))).unwrap();
    assert!(options.claim && !options.meme_only && options.unlock_profitable);
    assert!(options.allow_meme_resources && !options.dry_run);
    assert_eq!(options.max_unlock_cost, 200);
    assert_eq!(options.max_claim, 50);
    assert_eq!(options.queries(), &[24952, 29331, 29620, 25219]);
    let limit = fields
        .iter()
        .find(|field| field["name"] == "max_claim")
        .unwrap();
    assert_eq!(limit["min"], 0);
    assert_eq!(limit["max"], 50);
    let missing = Options::parse(None).unwrap();
    assert!(!missing.unlock_profitable && !missing.allow_meme_resources);
    assert_eq!(missing.max_claim, 50);
}
