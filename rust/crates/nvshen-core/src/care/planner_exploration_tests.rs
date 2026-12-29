use super::*;
use crate::{accounts::Binding, login::Channel};
const NOW: i64 = 1_794_196_800;
fn account(name: &str, rid: u32) -> Summary {
    Summary { id: name.into(), account: name.into(), channel: Channel::Gjx, note: String::new(), enabled: true,
        has_password: true, primary_role: Some(Binding { rid, server_id: "ns_300".into(), name: name.into() }) }
}
fn profile() -> Value {
    let mut profile = care::defaults();
    for kind in ["daily", "gem", "goldtouch"] { profile[kind]["enabled"] = json!(false); }
    profile["dispatch"]["enabled"] = json!(false); profile["dispatch"]["idle_enabled"] = json!(false);
    profile["exploration"]["enabled"] = json!(true); profile["exploration"]["time"] = json!("01:00"); profile
}
fn ledger() -> Ledger { Ledger::from_value(json!({"schema":1,"enabled":true,"roles":{},"future":{"null":null,"false":false}})).unwrap() }
fn identity(account: &Summary) -> String { SelectedAccount::capture(account).unwrap().identity }

#[test]
fn exploration_effective_profile_keeps_saved_choices_hidden_fields_and_legacy_aliases_unchanged() {
    let original = json!({"floors":0,"max_rounds":1,"do_fight":false,"skip_fight":false,"next_floor":false,"dry_run":true,
        "claim_order":false,"future":{"null":null,"false":false,"zero":0},"heroexpedit":false,"reset_2day":true});
    let before = original.clone(); let profile = profile();
    let effective = effective_options("interstellar", &original, &profile).unwrap();
    assert_eq!(original, before); assert_eq!(effective["floors"], 3); assert_eq!(effective["max_rounds"], 240);
    for key in ["do_fight", "skip_fight", "next_floor"] { assert_eq!(effective[key], true); }
    assert_eq!(effective["dry_run"], false); assert_eq!(effective["claim_order"], false); assert_eq!(effective["future"], before["future"]);
    assert_eq!(effective["heroexpedit"], false); assert_eq!(effective["reset_2day"], true);
    let mut settings = profile.clone(); settings["exploration"]["max_rooms"] = json!(5000);
    let saved = json!({"advance":false,"max_rooms":1,"dry_run":true,"mora_bet":0,"claim_box":false,"future":null});
    let effective = effective_options("labyrinth", &saved, &settings).unwrap();
    assert_eq!(effective, json!({"advance":true,"max_rooms":5000,"dry_run":false,"mora_bet":0,"claim_box":false,"future":null}));
    assert_eq!(saved["max_rooms"], 1);
}

#[test]
fn exploration_native_plan_respects_own_start_time_and_retains_other_module_fences() {
    let account = account("care-exploration", 7); let key = identity(&account); let mut ledger = ledger();
    ledger.value["roles"][&key] = json!({"maintenance_state":"blocked","daily_state":"blocked","future":17});
    let profile = profile(); let before = ledger.value.clone();
    let midnight = NOW - (NOW + 28800).rem_euclid(86400);
    assert!(ledger.plan_native315(&[account.clone()], &profile, midnight + 3599).unwrap().is_none());
    let plan = ledger.plan_native315(&[account], &profile, midnight + 3600).unwrap().unwrap();
    assert_eq!(plan.kind(), "interstellar"); assert_eq!(ledger.value, before);
    let reserved = ledger.reserve(&plan).unwrap();
    assert_eq!(reserved.value["roles"][&key]["interstellar_state"], "reserved");
    assert_eq!(reserved.value["roles"][&key]["maintenance_state"], "blocked");
    assert_eq!(reserved.value["roles"][&key]["future"], 17);
}

#[test]
fn exploration_completed_day_and_next_at_follow_server_day_and_original_clock() {
    use crate::care::runtime_store::exploration::{Disposition, Report};
    let account = account("care-exploration", 7); let key = identity(&account); let profile = profile();
    let ledger = ledger(); let plan = ledger.plan_native315(&[account.clone()], &profile, NOW).unwrap().unwrap();
    let completion = finish::Completion::from_exploration(&plan, &[Report { gem:None, identity: key.clone(), at: NOW, disposition: Disposition::Complete }]).unwrap();
    let done = completion.apply(&ledger.reserve(&plan).unwrap(), &plan).unwrap();
    assert_eq!(done.value["roles"][&key]["interstellar_state"], "done");
    assert_eq!(done.value["roles"][&key]["interstellar_day"], plan.day);
    let tomorrow = NOW - (NOW + 28800).rem_euclid(86400) + 86400 + 3600;
    assert_eq!(done.value["roles"][&key]["interstellar_next_at"], json!(tomorrow as f64));
    assert_eq!(done.plan_native315(&[account.clone()], &profile, NOW + 60).unwrap().unwrap().kind(), "labyrinth");
    let maze = done.plan_native315(&[account.clone()], &profile, NOW + 60).unwrap().unwrap();
    let maze_completion = finish::Completion::from_exploration(&maze, &[Report { gem:None,
        identity: key, at: NOW + 60, disposition: Disposition::Complete,
    }]).unwrap();
    let both_done = maze_completion.apply(&done.reserve(&maze).unwrap(), &maze).unwrap();
    assert_eq!(both_done.plan_native315(&[account], &profile, tomorrow).unwrap().unwrap().kind(), "interstellar");
}

#[test]
fn exploration_unknown_blocks_same_mode_across_day_while_other_mode_remains_due() {
    use crate::care::runtime_store::exploration::{Disposition, Report};
    let account = account("care-exploration", 7); let key = identity(&account); let profile = profile();
    let ledger = ledger(); let plan = ledger.plan_native315(&[account.clone()], &profile, NOW).unwrap().unwrap();
    let completion = finish::Completion::from_exploration(&plan, &[Report { gem:None, identity: key.clone(), at: NOW, disposition: Disposition::Blocked }]).unwrap();
    let blocked = completion.apply(&ledger.reserve(&plan).unwrap(), &plan).unwrap();
    assert_eq!(blocked.value["roles"][&key]["interstellar_state"], "blocked");
    assert!(blocked.value["roles"][&key].get("interstellar_day").is_none());
    let restored = Ledger::from_value(serde_json::from_slice(&serde_json::to_vec(blocked.value()).unwrap()).unwrap()).unwrap();
    assert_eq!(restored.plan_native315(&[account], &profile, NOW + 86400).unwrap().unwrap().kind(), "labyrinth");
}

#[test]
fn exploration_unstarted_retry_uses_interval_and_cannot_mark_service_day_complete() {
    use crate::care::runtime_store::exploration::{Disposition, Report};
    let account = account("care-exploration", 7); let key = identity(&account); let mut profile = profile();
    profile["exploration"]["labyrinth"] = json!(false); profile["exploration"]["interval_min"] = json!(17);
    let ledger = ledger(); let plan = ledger.plan_native315(&[account.clone()], &profile, NOW).unwrap().unwrap();
    for disposition in [Disposition::NotStarted, Disposition::Retryable] {
        let completion = finish::Completion::from_exploration(&plan, &[Report { gem:None, identity: key.clone(), at: NOW + 7, disposition }]).unwrap();
        let retry = completion.apply(&ledger.reserve(&plan).unwrap(), &plan).unwrap();
        assert!(retry.value["roles"][&key].get("interstellar_day").is_none());
        assert_eq!(retry.value["roles"][&key]["interstellar_next_at"], json!((NOW + 7 + 17 * 60) as f64));
        assert!(retry.plan_native315(&[account.clone()], &profile, NOW + 17 * 60).unwrap().is_none());
        assert_eq!(retry.plan_native315(&[account.clone()], &profile, NOW + 7 + 17 * 60).unwrap().unwrap().kind(), "interstellar");
    }
}

#[test]
fn exploration_role_overrides_batch_only_equal_profiles_and_reject_duplicate_role_aliases() {
    let first = account("first", 7); let second = account("second", 8); let mut profile = profile();
    let first_key = identity(&first); let mut first_profile = profile.clone();
    first_profile["exploration"]["max_rooms"] = json!(57); first_profile.as_object_mut().unwrap().remove("roles"); profile["roles"][&first_key] = first_profile;
    let plan = ledger().plan_native315(&[first.clone(), second.clone()], &profile, NOW).unwrap().unwrap();
    assert_eq!(plan.account_ids(), vec![first.id.clone()]);
    assert_eq!(plan.exploration_options(&first_key, &json!({})).unwrap()["floors"], 3);
    let mut alias = account("same-role-other-alias", 7); alias.channel = Channel::Gjx;
    assert!(ledger().plan_native315(&[first, alias], &profile, NOW).is_err());
}
