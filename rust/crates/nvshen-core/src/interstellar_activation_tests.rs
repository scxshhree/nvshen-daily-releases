//! Independent public47 qualification after the complete closed main.
#[test]
fn interstellar_activation_preserves_every_prior_key_and_opens_only_the_original_selected_module(){
    const PRIOR:&[&str]=&["resources","sign","mail","dailygift","online","goldtouch","mainquest","feat","7day","yueka","actbox","fund","vipgift","gapscan","bag","friendenergy","dramabox","hallows","shops","hangji","lucky","eliteclaim","actdaily","actchest","7goal","7goallev","vediolike","pvp","homepet","ts","festival","orderact","giftcode","donate","tower","equipmake","dailytask","date","fastcombat","battlepass","dispatch","stonedun","arena","usegift","guildboss","guildbox","crossarena"];
    assert_eq!(&crate::tasks::ENABLED[..47],PRIOR);assert_eq!(crate::tasks::ENABLED.len(),97);assert_eq!(crate::tasks::ENABLED[47],"interstellar");assert_eq!(crate::status().unwrap().executable_tasks,97);assert!(crate::plan(&["interstellar".into()]).unwrap().runnable);
    let row=crate::tasks().unwrap().into_iter().find(|row|row.key=="interstellar").unwrap();assert!(row.selected_by_default);assert!(crate::tasks::RewardOptions::from_saved("interstellar",&serde_json::json!({"do_fight":true})).is_err());assert!(!crate::receipts::TASKS.contains(&"interstellar"));assert!(!crate::daily_complete::BRIDGED_PRODUCERS.contains(&"interstellar"));
    for key in["helper","blackshop","guildsecret","bossrealm"]{assert!(crate::tasks::ENABLED.contains(&key));assert!(crate::plan(&[key.into()]).unwrap().runnable);}
    for key in["actclaim"]{assert!(crate::tasks::ENABLED.contains(&key));}
}
#[cfg(windows)]
#[tokio::test]
async fn interstellar_activation_actual_saved_service_without_closed_test_owner_continues_original_sign(){
    crate::transport::recruit_native_read::action::tests::arena235_tests::interstellar_native_tests::activation_interstellar_then_sign().await;
}
