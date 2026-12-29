#[test]
fn complete_date_consumer_does_not_enable_public_catalogue_or_financial_actions() {
    assert!(crate::tasks::ENABLED.contains(&"date"));
    assert!(!crate::receipts::TASKS.contains(&"date"));
}
