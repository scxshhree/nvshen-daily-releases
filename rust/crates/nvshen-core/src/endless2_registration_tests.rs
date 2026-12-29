#[test]
fn endless2_complete_module_keeps_original_public_gate_and_typed_only_saved_authority(){
 assert!(crate::tasks::ENABLED.contains(&"endless2"));assert!(crate::plan(&["endless2".into()]).unwrap().runnable);
 assert!(!crate::tasks().unwrap().into_iter().find(|row|row.key=="endless2").unwrap().selected_by_default);
 assert!(crate::tasks::RewardOptions::from_saved("endless2",&serde_json::json!({})).is_err());
}
