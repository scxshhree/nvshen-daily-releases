use crate::{stonedun::StonedunOptions, tasks::RewardOptions};
use serde_json::{json,Value};

#[test]
fn public42_preserves_all_original41_keys_and_appends_only_canonical_daily_dungeons() {
    let original=[
        "resources","sign","mail","dailygift","online","goldtouch","mainquest","feat",
        "7day","yueka","actbox","fund","vipgift","gapscan","bag","friendenergy",
        "dramabox","hallows","shops","hangji","lucky","eliteclaim","actdaily","actchest",
        "7goal","7goallev","vediolike","pvp","homepet","ts","festival","orderact",
        "giftcode","donate","tower","equipmake","dailytask","date","fastcombat",
        "battlepass","dispatch",
    ];
    let expected=original.into_iter().chain(["stonedun","arena", "usegift", "guildboss", "guildbox", "crossarena", "interstellar", "labyrinth", "crossladder", "stargodup", "wish", "trial", "training", "exchange", "mallbuy", "mallbuy_daily", "arenateam", "arenamany", "practise", "primus", "heaven", "element", "bossrealm", "helper", "blackshop", "guildsecret", "gemrealm", "elitematch"]).collect::<Vec<_>>();
    let status=crate::status().unwrap();
    assert_eq!(&crate::tasks::ENABLED[..expected.len()], expected);
    assert_eq!(&status.executable_task_keys[..expected.len()], expected);
    assert_eq!(status.executable_tasks,97);
    assert_eq!(status.tasks,97);
    assert!(crate::plan(&["stonedun".into(),"resources".into()]).unwrap().runnable);
    assert!(crate::plan(&["stonedun".into(),"stonedun".into()]).is_err());
    assert!(crate::plan(&["stonedun".into(),"recruit".into()]).unwrap().runnable);
    assert!(!crate::receipts::TASKS.contains(&"stonedun"));
    assert!(RewardOptions::from_saved("stonedun",&json!({"dry_run":false})).is_err());
}

#[test]
fn public42_existing_editor_defaults_keep_paid_switch_exact_and_unknown_fields_survive() {
    let contract:Value=serde_json::from_str(include_str!("../../../data/settings-contract.json")).unwrap();
    let fields=contract["params"]["stonedun"]["fields"].as_array().unwrap();
    let mut row=Value::Object(fields.iter().map(|field|(
        field["name"].as_str().unwrap().to_owned(),field["default"].clone(),
    )).collect());
    assert_eq!(fields.len(),7);
    row["future"]=json!({"retained":true});
    let options=StonedunOptions::parse_normalized(&row).unwrap();
    assert_eq!(options.saved_values()["future"],row["future"]);
    assert_eq!(options.max_sweep(),6);
    assert!(options.star_full() && options.sweep() && options.do_challenge());
    for explicit in [false,true] {
        row["star_full"]=json!(explicit);
        assert_eq!(StonedunOptions::parse_normalized(&row).unwrap().star_full(),explicit);
    }
}
