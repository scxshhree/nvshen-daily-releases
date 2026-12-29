#[test]
fn festivalclaim_complete_source_stays_dormant_until_independent_activation(){
    assert!(crate::tasks::ENABLED.contains(&"festivalclaim"));assert!(crate::plan(&["festivalclaim".into()]).unwrap().runnable);
    assert_eq!(crate::tasks::ENABLED.len(),97);
    assert!(crate::tasks::RewardOptions::from_saved("festivalclaim",&serde_json::json!({"dry_run":false})).is_err());
    let specs:serde_json::Value=serde_json::from_str(include_str!("../../../data/settings-contract.json")).unwrap();let fields=specs["params"]["festivalclaim"]["fields"].as_array().unwrap();
    assert_eq!(fields.iter().map(|field|field["name"].as_str().unwrap()).collect::<Vec<_>>(),vec!["dry_run","do_festival","do_holiday","do_hook"]);
    assert!(crate::receipts::TASKS.contains(&"festivalclaim"));
}
#[test]
fn festivalclaim_generic_writer_bytes_cannot_be_obtained_from_flat_reward_options(){
    for values in [serde_json::json!({}),serde_json::json!({"do_festival":false,"do_holiday":false,"do_hook":false}),serde_json::json!({"command":16604,"effect":"mutation"})]{
        assert!(crate::tasks::RewardOptions::from_saved("festivalclaim",&values).is_err());
    }
}
