//! Pure compiled configuration/option checks; not native acceptance.
use super::*;
#[test]
fn guildsecret_exact_original_250_boss_five_pass_cycle_and_reward_contract(){
 let rules=Rules::bundled().unwrap();assert_eq!(rules.bosses.len(),250);assert_eq!(rules.reset_interval,172800);assert_eq!(rules.player_reset_interval,172800);assert_eq!(rules.free_count,2);assert_eq!(rules.buy_count,2);
 let mut passes=BTreeSet::new();for boss in rules.bosses.values(){passes.insert(boss.pass);assert_eq!(boss.active_cost,1500);assert_eq!(boss.duration,86400);assert_eq!(boss.rewards.iter().map(|award|award.progress).collect::<BTreeSet<_>>(),BTreeSet::from([0,300,600]));}assert_eq!(passes,BTreeSet::from([1,2,3,4,5]));
}
#[test]
fn guildsecret_boolean_integer_defaults_and_raw_unknown_saved_values_roundtrip(){
 let absent=Options::parse(&Value::Null).unwrap();assert!(!absent.start);assert!(!absent.challenge);assert!(absent.claim);assert!(absent.sweep);assert!(!absent.pursue);assert_eq!(absent.maximum,2);assert!(!absent.allow_guild_spend);assert_eq!(absent.saved(),&Value::Null);
 let raw=json!({"start":false,"challenge":false,"claim":false,"sweep":false,"pursue":false,"dry_run":false,"allow_guild_spend":false,"max_actions":0,"boss_id":0,"future":{"false":false,"zero":0,"empty":[],"raw":"unchanged"}});
 let parsed=Options::parse(&raw).unwrap();assert!(!parsed.writes());assert_eq!(parsed.saved(),&raw);
 for raw in[json!({"start":1}),json!({"challenge":"true"}),json!({"claim":0}),json!({"sweep":null}),json!({"pursue":1}),json!({"allow_guild_spend":"yes"}),json!({"dry_run":0}),json!({"max_actions":true}),json!({"max_actions":5}),json!({"boss_id":true}),json!({"boss_id":123})]{assert!(Options::parse(&raw).is_err());}
}
#[test]
fn guildsecret_independent_daily_derivation_cannot_expand_original_paid_or_action_options(){
 let saved=json!({"start":false,"allow_guild_spend":false,"challenge":false,"max_actions":0});assert!(Options::replay(&saved,Some(&saved)).is_ok());
 assert!(Options::replay(&saved,Some(&json!({"start":true,"allow_guild_spend":true,"challenge":true,"max_actions":4,"boss_id":91001}))).is_err());
 assert!(crate::tasks::ENABLED.contains(&"guildsecret"));assert!(crate::plan(&["guildsecret".into()]).unwrap().runnable);assert!(crate::tasks::RewardOptions::from_saved("guildsecret",&json!({})).is_err());assert!(!crate::daily_complete::BRIDGED_PRODUCERS.contains(&"guildsecret"));
}

#[cfg(windows)]
#[test]
fn guildsecret_real_saved_store_parameter_connection_merges_raw_unknown_false_zero_without_rewriting_source(){
 let root=tempfile::tempdir().unwrap();let source=root.path().join("legacy");std::fs::create_dir(&source).unwrap();
 let value=json!({"start":false,"claim":false,"challenge":false,"allow_guild_spend":false,"max_actions":0,"boss_id":0,"dry_run":false,"future":{"false":false,"zero":0,"empty":[]}});
 let raw=serde_json::to_vec(&json!({"guildsecret":value})).unwrap();std::fs::write(source.join("task_params.json"),&raw).unwrap();
 let store=crate::settings::Store::new(root.path().join("settings.protected"));let imported=store.import_folder(None,&source).unwrap();
 let saved=store.save_task(imported.revision.as_deref(),"guildsecret",json!({"challenge":true})).unwrap();let source=source.canonicalize().unwrap();
 let original=crate::settings::guildsecret::Original::capture(&store,saved.revision.as_deref(),Some(&source)).unwrap();
 assert_eq!(original.options()["challenge"],true);assert_eq!(original.options()["claim"],false);assert_eq!(original.options()["max_actions"],0);assert_eq!(original.options()["future"],value["future"]);assert!(!Options::parse(original.options()).unwrap().writes());
 original.current().unwrap();assert_eq!(std::fs::read(source.join("task_params.json")).unwrap(),raw);
 let reopened=crate::settings::Store::new(root.path().join("settings.protected"));assert_eq!(reopened.snapshot().unwrap().revision,saved.revision);
 assert!(reopened.save_task(imported.revision.as_deref(),"guildsecret",json!({"claim":true})).is_err());
}
