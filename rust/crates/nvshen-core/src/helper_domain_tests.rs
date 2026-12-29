use super::*;

fn options(value: Value) -> Options { Options::from_saved(Some(&value)).unwrap() }
fn reply() -> Value { json!({"results":(0..11).map(|_|json!({"code":1,"item_list":[]})).collect::<Vec<_>>()}) }
fn productive(value: &mut Value, index: usize) { value["results"][index]["item_list"] = json!([{"item_bid":1,"item_num":100}]); }

#[test]
fn helper_none_null_empty_use_product_defaults_not_saved_user_counts() {
    let absent = Options::from_saved(None).unwrap();
    for value in [Value::Null, json!({})] { let effective=options(value);assert_eq!(effective.values, absent.values);assert_eq!(effective.dry_run,absent.dry_run); }
    assert_eq!(absent.values, [1,1,0,0,1,0,1,1,1,1,1,1,1]);
    assert_eq!(absent.selected_paid_point_tiers(), Vec::<u8>::new());
    assert_eq!(absent.disposition(), Disposition::RequiresNativeAdmission);
}

#[test]
fn helper_partial_maps_leave_every_omitted_action_off() {
    let value = options(json!({"tower_sweep":2}));
    assert_eq!(value.values, [0,0,0,0,2,0,0,0,0,0,0,0,0]);
    assert_eq!(value.value("tower_sweep"), Some(2));
    assert_eq!(value.value("invented"), None);
    for value in [json!({"dry_run":false}), json!({"unknown_saved_field":true}), json!({"dj_1":false})] {
        assert_eq!(options(value).disposition(), Disposition::Disabled);
    }
}

#[test]
fn helper_saved_paid_switches_are_retained_for_later_native_admission() {
    for (value, expected) in [(json!({"dj_2":true}),vec![2]), (json!({"dj_3":1}),vec![3]), (json!({"dj_2":1,"dj_3":true}),vec![2,3])] {
        let value = options(value);
        assert_eq!(value.selected_paid_point_tiers(), expected);
        assert_eq!(value.disposition(), Disposition::RequiresNativeAdmission);
    }
}

#[test]
fn helper_original_raw_missing_null_empty_and_unknown_values_remain_distinct_from_effective_switches() {
    for raw in [Value::Null,json!({}),json!({"dj_1":true,"future":{"empty":[],"zero":0,"false":false}})] {
        let options=Options::parse(Some(&raw)).unwrap();assert_eq!(options.saved(),&raw);
        assert_eq!(options.request_body()["args"].as_array().unwrap().len(),13);
    }
}

#[test]
fn helper_preview_does_not_enable_omitted_work() {
    let value = options(json!({"dry_run":true}));
    assert!(value.dry_run());
    assert_eq!(value.values, [0;13]);
    assert_eq!(value.disposition(), Disposition::Preview);
    assert_eq!(options(json!({"dry_run":true,"dj_2":true})).selected_paid_point_tiers(), vec![2]);
}

#[test]
fn helper_invalid_shapes_types_and_boundaries_are_rejected() {
    for value in [json!([]), json!(false), json!(1), json!("x"), json!({"dj_1":"true"}), json!({"dj_1":2}), json!({"tower_sweep":true}), json!({"tower_sweep":-1}), json!({"dungeon_sweep_3":11}), json!({"guild_donate":3}), json!({"dry_run":0}), json!({"dry_run":"false"}), json!({"dj_1":null}), json!({"dj_1":1.0}), json!({"tower_sweep":1.0})] {
        assert!(Options::from_saved(Some(&value)).is_err(), "{value}");
    }
}

#[test]
fn helper_all_thirteen_switch_boundaries_match_original_types() {
    for (index,key) in KEYS.iter().enumerate() {
        let sweep = matches!(index,4|5|8..=12);
        for number in 0..=10 {
            let value = json!({*key:number});
            assert_eq!(Options::from_saved(Some(&value)).is_ok(), sweep || number<=1, "{key}={number}");
        }
        for flag in [true,false] {
            let value = json!({*key:flag});
            assert_eq!(Options::from_saved(Some(&value)).is_ok(), !sweep, "{key}={flag}");
        }
    }
}

#[test]
fn helper_wire_body_contains_exact_native_thirteen_ordered_switches() {
    let value = options(json!({"dj_1":true})).request_body();
    assert_eq!(value.as_object().unwrap().len(),1);
    let args = value["args"].as_array().unwrap();
    assert_eq!(args.len(),13);
    for (index,arg) in args.iter().enumerate() {
        assert_eq!(arg,&json!({"key":KEYS[index],"val":u8::from(index==1)}));
    }
}

#[test]
fn helper_thirteen_switches_map_to_eleven_native_categories() {
    for tier in ["dj_1","dj_2","dj_3"] {
        let mut value=reply(); productive(&mut value,1);
        let report=NativeReport::validate(&value,&options(json!({tier:1}))).unwrap();
        assert_eq!(report.categories().len(),11);
        assert_eq!(report.productive_categories(),1);
        assert_eq!(report.categories()[1].name,"金幣點金");
        assert_eq!(report.outcome(),Outcome::Completed);
    }
}

#[test]
fn helper_empty_outputs_mean_zero_productive_categories_and_ready() {
    let report=NativeReport::validate(&reply(),&options(json!({"dj_1":true}))).unwrap();
    assert_eq!(report.productive_categories(),0);
    assert_eq!(report.outcome(),Outcome::Ready);
    assert!(report.failed_categories().next().is_none());
}

#[test]
fn helper_selected_failure_retains_other_reported_output() {
    let mut value=reply(); productive(&mut value,0); value["results"][1]["code"]=json!(0);
    let report=NativeReport::validate(&value,&options(json!({"fp_switch":true,"dj_1":true}))).unwrap();
    assert_eq!(report.productive_categories(),1);
    assert_eq!(report.outcome(),Outcome::Failed);
    assert_eq!(report.failed_categories().map(|c|c.name).collect::<Vec<_>>(),vec!["金幣點金"]);
}

#[test]
fn helper_disabled_failure_does_not_fail_selected_work() {
    let mut value=reply(); value["results"][2]["code"]=json!(0);
    let report=NativeReport::validate(&value,&options(json!({"dj_1":true}))).unwrap();
    assert_eq!(report.outcome(),Outcome::Ready);
}

#[test]
fn helper_native_code_two_is_guild_failure_and_empty_source_box_ready() {
    let mut value=reply(); value["results"][3]["code"]=json!(2);
    let report=NativeReport::validate(&value,&options(json!({"guild_dun_sweep":1}))).unwrap();
    assert_eq!(report.outcome(),Outcome::Failed);
    assert!(report.categories()[3].needs_manual_damage());
    let mut value=reply(); value["results"][5]["code"]=json!(2);
    let report=NativeReport::validate(&value,&options(json!({"egg_switch":true}))).unwrap();
    assert_eq!(report.outcome(),Outcome::Ready);
    assert!(report.categories()[5].successful);
}

#[test]
fn helper_unknown_codes_in_every_category_are_rejected() {
    for index in 0..11 {
        for code in [if matches!(index,3|5){3}else{2},255] {
            let mut value=reply(); value["results"][index]["code"]=json!(code);
            assert!(NativeReport::validate(&value,&options(json!({"dj_1":true}))).is_err());
        }
    }
}

#[test]
fn helper_missing_extra_or_thirteen_result_rows_are_rejected() {
    for value in [Value::Null,json!({}),json!({"results":null}),json!({"results":{}})] {
        assert!(NativeReport::validate(&value,&options(json!({"dj_1":true}))).is_err());
    }
    for count in [0,1,10,12,13] {
        let value=json!({"results":(0..count).map(|_|json!({"code":1,"item_list":[]})).collect::<Vec<_>>()});
        assert!(NativeReport::validate(&value,&options(json!({"dj_1":true}))).is_err());
    }
}

#[test]
fn helper_reply_and_nested_fields_must_be_exact() {
    for path in [0,1,2] {
        let mut value=reply();
        if path==0 { value["_trailing"]=json!(false); }
        if path==1 { value["results"][1]["extra"]=json!(0); }
        if path==2 { productive(&mut value,1); value["results"][1]["item_list"][0]["extra"]=json!(0); }
        assert!(NativeReport::validate(&value,&options(json!({"dj_1":true}))).is_err());
    }
    for field in ["code","item_list"] {
        let mut value=reply(); value["results"][1].as_object_mut().unwrap().remove(field);
        assert!(NativeReport::validate(&value,&options(json!({"dj_1":true}))).is_err());
    }
}

#[test]
fn helper_result_integer_types_and_original_bounds_are_strict() {
    for code in [json!(true),json!(-1),json!(256),json!(1.0),Value::Null] {
        let mut value=reply(); value["results"][1]["code"]=code;
        assert!(NativeReport::validate(&value,&options(json!({"dj_1":true}))).is_err());
    }
    for field in ["item_bid","item_num"] {
        for number in [json!(0),json!(true),json!(-1),json!(4294967296u64),json!(1.0),Value::Null] {
            let mut value=reply(); productive(&mut value,1); value["results"][1]["item_list"][0][field]=number;
            assert!(NativeReport::validate(&value,&options(json!({"dj_1":true}))).is_err());
        }
    }
    let mut value=reply(); value["results"][1]["item_list"]=json!([{"item_bid":u32::MAX,"item_num":u32::MAX}]);
    assert!(NativeReport::validate(&value,&options(json!({"dj_1":true}))).is_ok());
}

#[test]
fn helper_unselected_or_failed_category_cannot_report_items() {
    for (index,code) in [(0,1),(1,0),(3,2)] {
        let mut value=reply(); productive(&mut value,index); value["results"][index]["code"]=json!(code);
        assert!(NativeReport::validate(&value,&options(json!({"dj_1":true,"guild_dun_sweep":1}))).is_err());
    }
}

#[test]
fn helper_duplicate_native_stacks_remain_in_order_and_count_as_one_category() {
    let mut value=reply(); value["results"][5]["item_list"]=json!([{"item_bid":111003,"item_num":1},{"item_bid":111003,"item_num":2}]);
    let report=NativeReport::validate(&value,&options(json!({"egg_switch":1}))).unwrap();
    assert_eq!(report.categories()[5].items,vec![ItemStack{bid:111003,amount:1},ItemStack{bid:111003,amount:2}]);
    assert_eq!(report.productive_categories(),1);
    assert_eq!(report.evidence()["categories"][5]["item_list"],value["results"][5]["item_list"]);
}

#[test]
fn helper_source_box_code_two_preserves_original_award_acceptance() {
    let mut value=reply(); productive(&mut value,5); value["results"][5]["code"]=json!(2);
    let report=NativeReport::validate(&value,&options(json!({"egg_switch":true}))).unwrap();
    assert_eq!(report.outcome(),Outcome::Completed);
    assert_eq!(report.productive_categories(),1);
}

#[test]
fn helper_original_array_bound_is_retained() {
    let mut value=reply();
    value["results"][1]["item_list"]=json!((0..65536).map(|_|json!({"item_bid":1,"item_num":1})).collect::<Vec<_>>());
    assert!(NativeReport::validate(&value,&options(json!({"dj_1":true}))).is_err());
    value["results"][1]["item_list"].as_array_mut().unwrap().pop();
    assert_eq!(NativeReport::validate(&value,&options(json!({"dj_1":true}))).unwrap().categories()[1].items.len(),65535);
}

#[test]
fn helper_preview_and_disabled_cannot_apply_a_cached_execution_report() {
    for value in [json!({"dry_run":true,"dj_1":true}),json!({"dj_1":false})] {
        assert!(NativeReport::validate(&reply(),&options(value)).is_err());
    }
}

#[test]
fn helper_invalid_last_category_cannot_publish_a_partial_native_report() {
    let mut value=reply(); productive(&mut value,1); value["results"][10]["code"]=json!(99);
    assert!(NativeReport::validate(&value,&options(json!({"dj_1":true}))).is_err());
}
