use super::*;
#[test]
fn endless_r2_daily_zero_range_keeps_original_row_until_actual_selection_is_needed(){
    let saved=json!({"daily_only":true,"formation":0,"want":0,"unknown":{"flag":false},"rounds":0});
    let parsed=Options::parse(Some(&saved)).unwrap();assert_eq!(parsed.saved(),&saved);assert_eq!(parsed.mode,Mode::Daily);assert!(parsed.check_selection().is_err());
    let derived=Options::complete_daily(&saved).unwrap();assert_eq!(derived.saved(),&saved);assert_eq!(derived.derived().unwrap()["formation"],0);assert_eq!(derived.derived().unwrap()["want"],0);assert_eq!(derived.derived().unwrap()["unknown"],saved["unknown"]);assert!(derived.check_selection().is_err());
}
#[test]
fn endless_r2_deferred_daily_range_does_not_defer_integer_flag_full_or_preview_errors(){
    for saved in[json!({"formation":"bad"}),json!({"want":null}),json!({"daily_only":0}),json!({"resume_only":"false"}),json!({"dry_run":0}),json!({"daily_only":false,"formation":0,"want":0}),json!({"dry_run":true,"formation":0,"want":0})]{assert!(Options::parse(Some(&saved)).is_err());}
    let resume=json!({"resume_only":true,"formation":0,"want":0});assert_eq!(Options::parse(Some(&resume)).unwrap().mode,Mode::Resume);
}
