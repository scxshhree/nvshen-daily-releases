//! Definitions only: original normalization and scheduler input boundaries.
use super::*;
fn care()->Value {let mut value=crate::care::defaults();value["dispatch"]["idle_enabled"]=json!(true);value}

#[test]
fn manual_daily_batch_preview_respects_retry_exclusions_and_finalizer() {
    let saved = json!({"actchain": {
        "retry_keys": ["hangji", "dispatch", "orderact", "mail", "goldtouch", "festival"],
        "excluded_keys": ["mail"], "claim_festival": false
    }});
    assert_eq!(manual_display_order(&saved, false).unwrap(),
        ["goldtouch", "dispatch", "hangji", "actdaily", "orderact"]);
    assert_eq!(manual_display_order(&json!({"actchain":{"retry_keys":[]}}), true).unwrap(), ["actdaily"]);
    assert_eq!(manual_display_order(&Value::Null, false).unwrap().len(), KEYS.len() + 1);
}

#[test]
fn daily_dispatch_keeps_nonzero_limits(){
    let input=json!({"dispatch":{"max_orders":3,"refresh_max":7}});
    let (_,params)=simple_daily_profile(&input,false).unwrap();
    let d=&params["dispatch"];
    assert_eq!(d["max_orders"],3);
    assert_eq!(d["options"]["max_orders"],3);
    assert_eq!(d["refresh_max"],7);
    assert_eq!(d["options"]["max_refresh"],7);
}
#[test]
fn simple_daily132_matches_original_profile_for_both_dispatch_choices() {
    use sha2::{Digest, Sha256};
    let saved = json!({
        "actchain": {"claim_festival": false, "claim_passes": false},
        "dispatch": {"max_orders": 0, "refresh_max": 0, "idle_headroom": 4321},
        "tower": {"max_buy": 0},
        "stonedun": {"max_sweep": 99},
        "date": {"times": 0},
        "endless2": {"resume_only": true},
        "opaque": {"number": 18446744073709551615_u64, "false": false, "items": []}
    });
    let frozen = saved.clone();
    // Python daily_runtime.simple_daily_profile, serialized as sorted-key compact JSON.
    for (input, refresh, expected) in [
        (&Value::Null, false, "fe8995a35b25abf6afe467724b9044d4413c8625b5b582e70d8913521a81bc02"),
        (&json!({}), true, "a53642cb6534f8df3d0b1113e0f26f649c63f5a46661b04570d76ca2152f2040"),
        (&saved, false, "3b6fcb7cf8d4d8281534837eda26922aa1e04103d2ca527d4953f0940a9ec84e"),
        (&saved, true, "fcfb642bbf60ea6d2faf0794b478c948a58eb19cfa2ecfff70b5295d14498e46"),
    ] {
        let (keys, params) = simple_daily_profile(input, refresh).unwrap();
        assert_eq!(keys.first().unwrap(), "hangji");
        assert!(keys.iter().any(|key| key == "goldtouch"));
        assert!(params.get("sign").is_none());
        assert_eq!(params["dispatch"]["stop_on_coin"], !refresh);
        assert_eq!(&keys[16..23], ["guildboss", "endless2", "dispatch", "fastcombat", "element", "heaven", "bossrealm"]);
        // Keep the original parameter oracle, which was recorded with the v8 order.
        let v8_order = selected_keys(&params, false).unwrap();
        assert_eq!(params["stonedun"]["star_full"], false);
        // The historical oracle predates the free-only dungeon rule.
        let mut historical = params.clone();
        historical["stonedun"]["star_full"] = json!(true);
        let serialized = serde_json::to_vec(&json!([v8_order, historical])).unwrap();
        assert_eq!(format!("{:x}", Sha256::digest(serialized)), expected);
    }
    assert_eq!(saved, frozen);
}

#[test]
fn simple_daily132_rejects_invalid_profile_without_reusing_caretaker_defaults() {
    for invalid in [
        json!(false),
        json!([]),
        json!({"endless2": false}),
        json!({"dispatch": {"refresh_max": true}}),
        json!({"actchain": {"claim_passes": 1}}),
        json!({"mail": []}),
    ] {
        assert!(simple_daily_profile(&invalid, false).is_err(), "{invalid}");
        assert!(simple_daily_profile(&invalid, true).is_err(), "{invalid}");
    }
}

#[test]
fn manual_daily133_keeps_original_order_goldtouch_and_explicit_refresh_choice() {
    let original = json!({
        "dispatch": {"max_orders": 0, "refresh_max": 0, "idle_headroom": 4321, "note": "preserved"},
        "hangji": {"idle_headroom": 0, "future": []},
        "date": {"times": 0},
        "goldtouch": {"do_base": false},
        "opaque": {"zero": 0, "disabled": false}
    });
    let frozen = original.clone();
    for refresh in [false, true] {
        let profile = Profile::manual(&original, refresh, &BTreeMap::new(), None, false).unwrap();
        let (mut expected, _) = simple_daily_profile(&original, refresh).unwrap();
        expected.remove(0);
        expected.insert(expected.iter().position(|key| key == "dispatch").unwrap() + 1, "hangji".into());
        assert_eq!(profile.keys().iter().chain(profile.tail()).collect::<Vec<_>>(), expected.iter().collect::<Vec<_>>());
        assert_eq!(profile.keys().len() + profile.tail().len(), 28);
        assert_eq!(&profile.keys()[15..20], ["guildboss", "endless2", "dispatch", "hangji", "fastcombat"]);
        assert_eq!(profile.tail(), TAIL);
        assert_eq!(profile.step_parameters("goldtouch").unwrap()["do_base"], false);
        assert_eq!(profile.step_parameters("sign").unwrap(), &json!({}));
        assert_eq!(profile.step_parameters("date").unwrap()["times"], 0);
        assert_eq!(profile.parameters()["opaque"], frozen["opaque"]);
        assert_eq!(profile.step_parameters("hangji").unwrap(), &frozen["hangji"]);
        let dispatch = profile.step_parameters("dispatch").unwrap();
        assert_eq!(dispatch["stop_on_coin"], !refresh);
        assert_eq!(dispatch["diamond_refresh"], refresh);
        assert_eq!(dispatch["refresh_max"], if refresh { 1000 } else { 0 });
        assert_eq!(dispatch["max_orders"], 0);
        assert_eq!(dispatch["options"]["max_refresh"], 0);
        assert_eq!(dispatch["idle_headroom"], 0);
        assert_eq!(dispatch["note"], "preserved");
        assert_eq!(profile.manual_dispatch_refresh(), Some(refresh));
        assert_eq!(profile.original(), &frozen);
        let restored: Profile = serde_json::from_value(serde_json::to_value(&profile).unwrap()).unwrap();
        assert_eq!(restored, profile);
        assert!(restored.require_complete_replay_v8().is_err());
    }
    assert_eq!(original, frozen);
    let caretaker = Profile::caretaker(&original, &care(), &[], None, false).unwrap();
    assert!(!caretaker.keys().iter().any(|key| key == "goldtouch"));
    assert_eq!(caretaker.keys().iter().position(|key| key == "endless2"),
        caretaker.keys().iter().position(|key| key == "bossrealm").map(|index| index + 1));
    assert!(serde_json::to_value(&caretaker).unwrap().get("manual_dispatch_refresh").is_none());
    caretaker.require_complete_replay_v8().unwrap();
}

#[test]
fn manual_daily133_retains_saved_control_scope_and_merges_runtime_fences() {
    let original = json!({
        "actchain": {
            "claim_festival": false, "claim_passes": true,
            "excluded_keys": ["battlepass", "mail", "mail"],
            "retry_keys": ["goldtouch", "sign", "dispatch", "hangji", "battlepass", "orderact", "actclaim"],
            "skip_finalization": true, "future": {"empty": [], "zero": 0}
        }
    });
    let saved_only = Profile::manual(&original, false, &BTreeMap::new(), None, false).unwrap();
    assert_eq!(saved_only.keys(), &["sign", "goldtouch", "dispatch", "hangji"]);
    assert_eq!(saved_only.tail(), &["orderact", "actclaim"]);
    assert!(saved_only.finalization_blocked());
    let historical_exclusions = BTreeMap::from([("sign".into(), "pending".into()), ("mail".into(), "existing".into())]);
    let profile = Profile::manual(
        &original,
        false,
        &historical_exclusions,
        Some(&["hangji".into(), "sign".into(), "dispatch".into(), "orderact".into(), "festival".into()]),
        false,
    ).unwrap();
    assert_eq!(profile.keys(), &["dispatch", "hangji"]);
    assert_eq!(profile.tail(), &["orderact"]);
    assert_eq!(profile.exclusions(), &["battlepass", "mail", "sign"]);
    assert_eq!(profile.historical_exclusions(), &historical_exclusions);
    assert_eq!(profile.retry_keys().unwrap(), &["sign", "dispatch", "hangji", "orderact"]);
    assert!(profile.finalization_blocked());
    assert_eq!(profile.parameters()["actchain"]["future"], original["actchain"]["future"]);
    assert_eq!(profile.original(), &original);
}

#[test]
fn manual_daily133_distinguishes_empty_retry_absent_retry_and_invalid_controls() {
    let original = json!({"actchain": {"retry_keys": [], "skip_finalization": 1}});
    let profile = Profile::manual(&original, false, &BTreeMap::new(), None, false).unwrap();
    assert!(profile.keys().is_empty());
    assert!(profile.tail().is_empty());
    assert!(!profile.finalization_blocked());
    let profile = Profile::manual(
        &json!({"actchain": {"retry_keys": null, "claim_passes": false, "claim_festival": false}}),
        false, &BTreeMap::new(), None, true,
    ).unwrap();
    assert_eq!(profile.keys().len(), 24);
    assert_eq!(profile.tail(), &["actclaim"]);
    assert!(profile.finalization_blocked());
    for invalid in [
        json!({"actchain": {"excluded_keys": null}}),
        json!({"actchain": {"retry_keys": ["unexpected"]}}),
        json!({"actchain": {"retry_keys": [1]}}),
        json!({"actchain": {"retry_keys": false}}),
    ] {
        assert!(Profile::manual(&invalid, false, &BTreeMap::new(), None, false).is_err(), "{invalid}");
    }
}

#[test]
fn daily_complete_original_hidden_false_zero_empty_and_future_rows_remain_unmodified_in_derived_profile(){
    let input=json!({"actchain":{"do_gameplay":false,"dry_run":true,"claim_passes":false,"claim_festival":false,"future":{"zero":0,"flag":false,"empty":[]}},
        "tower":{"max_buy":0},"guildboss":{"buy_limit":0},"stonedun":{"max_sweep":0,"clear_free":false,"future":[]},"date":{"times":0},
        "feat":{"max_claim":0},"orderact":{"max_claim":0,"claim":false,"submit_tasks":false},"battlepass":{"max_claim":0,"unlock_profitable":false,"allow_meme_resources":false,"max_unlock_cost":0},
        "actclaim":{"free_pyramid":false},"opaque":{"untouched":[]}});
    let frozen=input.clone();let profile=Profile::caretaker(&input,&care(),&[],None,false).unwrap();assert_eq!(input,frozen);assert_eq!(profile.original(),&input);
    let params=profile.parameters();assert_eq!(params["actchain"]["claim_passes"],false);assert_eq!(params["actchain"]["claim_festival"],false);assert_eq!(params["actchain"]["future"],input["actchain"]["future"]);
    assert_eq!(params["opaque"],input["opaque"]);assert_eq!(params["tower"]["max_buy"],0);assert_eq!(params["guildboss"]["buy_limit"],0);assert_eq!(params["stonedun"]["max_sweep"],0);assert_eq!(params["stonedun"]["clear_free"],false);assert_eq!(params["date"]["times"],0);
    assert_eq!(params["actchain"]["do_gameplay"],true);assert_eq!(params["actchain"]["dry_run"],false);assert_eq!(params["battlepass"]["unlock_profitable"],false);assert_eq!(params["battlepass"]["max_unlock_cost"],0);
    assert_eq!(profile.tail(),&["actclaim"]);assert!(!profile.keys().iter().any(|key|key=="goldtouch"));
}
#[test]
fn daily_complete_exact_original_caps_manual_sweep_is_free_even_on_retry(){
    for saved in [json!({}),json!({"stonedun":{"star_full":true,"max_sweep":6}})] {
        let retry=vec!["stonedun".to_owned()];
        for keys in [None,Some(retry.as_slice())] {
            let profile=Profile::manual(&saved,false,&Default::default(),keys,false).unwrap();
            assert_eq!(profile.parameters()["stonedun"]["star_full"],false);
        }
    }
}
#[test]
fn daily_complete_exact_original_caps_paid_policy_and_gameplay_overlay_do_not_project_manual_parameters(){
    let input=json!({"tower":{"max_buy":99},"stonedun":{"max_sweep":99,"do_challenge":true,"star_full":true},"guildboss":{"buy_limit":99},"arena":{"target_wins":1,"max_buy":9},
        "fastcombat":{"times":1,"max_buy_gold":99,"buy_50":true},"feat":{"max_claim":50},"orderact":{"max_claim":50},"battlepass":{"max_claim":50},"festival":{"max_claim":200}});
    let profile=Profile::caretaker(&input,&care(),&[],None,false).unwrap();let p=profile.parameters();
    assert_eq!(p["stonedun"]["star_full"],false);
    assert_eq!(p["tower"]["max_buy"],1);assert_eq!(p["stonedun"]["max_sweep"],2);assert_eq!(p["stonedun"]["do_challenge"],false);assert_eq!(p["guildboss"]["buy_limit"],1);
    assert_eq!(p["arena"]["target_wins"],5);assert_eq!(p["arena"]["max_fights"],10);assert_eq!(p["arena"]["max_buy"],0);assert_eq!(p["arena"]["daily_five"],true);
    assert_eq!(p["recruit"],json!({"high_times":1,"normal_times":2,"friend_times":0,"allow_gold":false}));assert_eq!(p["equipmake"],json!({"dry_run":false,"base_id":0,"num":1,"times":1,"one_key":false}));
    assert_eq!(p["fastcombat"]["times"],5);assert_eq!(p["fastcombat"]["max_buy_gold"],0);assert_eq!(p["fastcombat"]["buy_50"],false);
    assert_eq!(p["feat"]["max_claim"],5);assert_eq!(p["orderact"]["max_claim"],20);assert_eq!(p["battlepass"]["max_claim"],20);assert_eq!(p["festival"]["max_claim"],60);
    assert_eq!(p["battlepass"]["unlock_profitable"],true);assert_eq!(p["battlepass"]["allow_meme_resources"],true);assert_eq!(p["battlepass"]["max_unlock_cost"],200);
}
#[test]
fn daily_complete_empty_retry_and_independent_finalizer_fence_keep_exact_original_meanings(){
    let empty:Vec<String>=vec![];let profile=Profile::caretaker(&json!({}),&care(),&[],Some(&empty),true).unwrap();
    assert!(profile.keys().is_empty());assert!(profile.tail().is_empty());assert!(profile.maintenance_keys().is_empty());assert!(profile.finalization_blocked());
    let retry=vec!["hangji".into(),"dispatch".into(),"battlepass".into(),"sign".into()];let excluded=vec!["battlepass".into()];
    let profile=Profile::caretaker(&json!({}),&care(),&excluded,Some(&retry),false).unwrap();assert_eq!(profile.keys(),&["sign","dispatch","hangji"]);assert!(profile.tail().is_empty());
    assert_eq!(profile.maintenance_keys(),&["dispatch","hangji"]);assert!(!profile.finalization_blocked());
}
#[test]
fn daily_complete_effective_caretaker_headroom_and_actual_gui_false_refresh_override_are_bound_separately_from_saved_rows(){
    let mut effective=care();effective["dispatch"]["idle_headroom"]=json!(0);effective["dispatch"]["diamond_refresh"]=json!(true);
    let input=json!({"hangji":{"idle_headroom":9000},"dispatch":{"max_orders":0,"refresh_max":0,"diamond_refresh":true,"future":{"zero":0}}});
    let profile=Profile::caretaker(&input,&effective,&[],None,false).unwrap();let p=profile.parameters();
    assert_eq!(profile.original(),&input);assert_eq!(p["hangji"]["idle_headroom"],0);assert_eq!(p["dispatch"]["idle_headroom"],0);assert_eq!(p["dispatch"]["max_orders"],0);assert_eq!(p["dispatch"]["refresh_max"],0);
    assert_eq!(p["dispatch"]["options"]["max_orders"],0);assert_eq!(p["dispatch"]["options"]["max_refresh"],0);assert_eq!(p["dispatch"]["diamond_refresh"],false);assert_eq!(p["dispatch"]["stop_on_coin"],true);assert_eq!(p["dispatch"]["future"],input["dispatch"]["future"]);
    effective["dispatch"]["enabled"]=json!(false);effective["dispatch"]["idle_enabled"]=json!(false);let profile=Profile::caretaker(&input,&effective,&[],None,false).unwrap();
    assert!(!profile.keys().iter().any(|key|["dispatch","hangji","goldtouch"].contains(&key.as_str())));assert!(profile.maintenance_keys().is_empty());
}
#[test]
fn daily_complete_original_invalid_boolean_integer_row_and_retry_names_refuse_without_mutating_inputs(){
    for input in [json!({"actchain":{"claim_passes":0}}),json!({"actchain":{"claim_festival":"false"}}),json!({"tower":{"max_buy":true}}),json!({"stonedun":{"max_sweep":-1}}),json!({"feat":{"max_claim":51}}),json!({"festival":{"max_claim":201}}),json!({"battlepass":{"max_unlock_cost":10001}}),json!({"battlepass":{"unlock_profitable":0}}),json!({"actclaim":{"free_pyramid":1}}),json!({"date":[]}),json!({"festivalclaim":false})]{let old=input.clone();assert!(Profile::caretaker(&input,&care(),&[],None,false).is_err());assert_eq!(input,old);}
    for retry in [vec!["unknown".into()],vec!["sign".into(),"sign".into()]]{assert!(Profile::caretaker(&json!({}),&care(),&[],Some(&retry),false).is_err());}
}
#[test]
fn daily_complete_missing_rows_have_native_default_objects_without_creating_saved_rows_or_losing_unknown_tail_fields(){
    let input=json!({"orderact":{"future":{"zero":0,"flag":false}},"festival":{"future":[],"expected_camp":46017}});
    let frozen=input.clone();let profile=Profile::caretaker(&input,&care(),&[],None,false).unwrap();
    assert_eq!(profile.original(),&frozen);assert!(input.get("sign").is_none());
    for key in KEYS{assert!(profile.step_parameters(key).unwrap().is_object(),"{key}");}
    assert_eq!(profile.step_parameters("sign").unwrap(),&json!({}));
    assert_eq!(profile.parameters()["orderact"]["future"],frozen["orderact"]["future"]);
    assert_eq!(profile.parameters()["festival"]["expected_camp"],46017);assert_eq!(profile.parameters()["festival"]["allow_closed"],true);
}
