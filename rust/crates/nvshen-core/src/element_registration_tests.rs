#[test]
fn element_complete_public_module_requires_original_typed_saved_authority(){
    assert!(crate::tasks::ENABLED.contains(&"element"));assert!(crate::plan(&["element".into()]).unwrap().runnable);
    assert!(!crate::tasks().unwrap().into_iter().find(|row|row.key=="element").unwrap().selected_by_default);
    assert!(crate::tasks::RewardOptions::from_saved("element",&serde_json::json!({})).is_err());
}
