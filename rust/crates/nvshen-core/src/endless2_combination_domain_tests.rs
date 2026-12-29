use super::*;
#[test]
fn endless_ci_daily_profile_retains_each_original_falsey_row_and_only_derives_wrapper_defaults(){
    let effective:Value=serde_json::from_str(include_str!("../../../data/settings-contract.json")).unwrap();let care=&effective["careDefaults"];
    for saved in[Value::Null,json!(false),json!(0),json!(0.0),json!(""),json!([])]{
        let rows=json!({"endless2":saved});let profile=crate::daily_complete::profile::Profile::caretaker(&rows,care,&[],Some(&["endless2".into()]),false).unwrap();
        assert_eq!(profile.original(),&rows);let derived=profile.step_parameters("endless2").unwrap();
        assert_eq!(derived,&json!({"daily_only":true,"resume_only":false}));let replay=Options::replay(&rows["endless2"],Some(derived)).unwrap();assert_eq!(replay.saved(),&saved);assert_eq!(replay.mode,Mode::Daily);assert!(!replay.dry);
    }
}
#[test]
fn endless_ci_daily_profile_refuses_truthy_bad_rows_and_keeps_other_domains_strict(){
    let contract:Value=serde_json::from_str(include_str!("../../../data/settings-contract.json")).unwrap();let care=&contract["careDefaults"];
    for value in[json!(true),json!(1),json!("false"),json!([0])]{let rows=json!({"endless2":value});assert!(crate::daily_complete::profile::Profile::caretaker(&rows,care,&[],None,false).is_err());}
    for rows in[json!({"heaven":false}),json!({"element":null}),json!({"festivalclaim":false}),json!({"date":[]})]{assert!(crate::daily_complete::profile::Profile::caretaker(&rows,care,&[],None,false).is_err());}
}
