#[test]
fn heaven_complete_public_module_requires_original_typed_saved_authority(){
 assert!(crate::tasks::ENABLED.contains(&"heaven"));assert!(crate::plan(&["heaven".into()]).unwrap().runnable);
 assert!(!crate::tasks().unwrap().into_iter().find(|row|row.key=="heaven").unwrap().selected_by_default);
 assert!(crate::tasks::RewardOptions::from_saved("heaven",&serde_json::json!({})).is_err());
}

#[test]
fn ruins_complete_route_keeps_original_public_gate_and_same_native_writer(){
 assert!(crate::tasks::ENABLED.contains(&"heavenruins"));assert!(crate::plan(&["heavenruins".into()]).unwrap().runnable);
 assert!(crate::tasks::RewardOptions::from_saved("heavenruins",&serde_json::json!({})).is_err());assert_eq!(crate::heaven::Route::Ruins.key(),"heavenruins");
}
