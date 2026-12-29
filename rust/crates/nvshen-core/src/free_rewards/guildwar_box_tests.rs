#[test]
fn receipt_action_is_not_a_public_catalogue_or_existing_financial_factory() {
    assert!(crate::tasks::ENABLED.contains(&"guildbox"));
    assert!(crate::tasks::RewardOptions::from_saved("guildbox",&serde_json::json!({})).is_err());
    assert!(crate::tasks::ENABLED.contains(&"guildwar"));
    assert!(crate::tasks::RewardOptions::from_saved("guildwar",&serde_json::json!({})).is_err());
    assert!(!crate::receipts::TASKS.contains(&"guildwar"));
}
