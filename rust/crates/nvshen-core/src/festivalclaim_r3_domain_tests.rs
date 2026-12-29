//! Original JSON child dictionary semantics only; these definitions are unrun.
use super::*;
use super::original_dict::OriginalDictionary;

#[test]
fn festivalclaim_r3_pair_children_preserve_false_zero_unknown_raw_and_override_total_dry_last(){
    let raw=json!({"festival":[["max_claim",2],["max_claim",0],["opaque",false],["dry_run",true]],"actclaim":[["free_pyramid",false],["opaque",0]],"hangji":[["idle_headroom",0],["opaque",[]]],"ts":[["opaque",false]],"starup":[["do",false],["opaque",0]]});
    let saved=json!({"dry_run":false,"do_festival":true,"do_holiday":true,"do_hook":true});
    let options=Options::parse(&saved,&raw).unwrap();assert_eq!(options.saved(),&saved);assert_eq!(options.original_tasks(),&raw);
    for key in["festival","actclaim","hangji","ts","starup"]{let derived=options.child(key).unwrap();assert_eq!(derived["dry_run"],false);assert!(derived.get("opaque").is_some());}
    assert_eq!(options.festival_maximum().unwrap(),0);assert_eq!(options.idle_headroom().unwrap(),0);assert_eq!(options.child("actclaim").unwrap()["free_pyramid"],false);
}
#[test]
fn festivalclaim_r3_python_duplicate_keys_keep_first_position_and_last_value_in_iterable_order(){
    let dictionary=OriginalDictionary::capture(&json!([["b",0],["a",false],["b",2],["a",[]],["c",0]])).unwrap();
    assert_eq!(dictionary.entries(),&[(json!("b"),json!(2)),(json!("a"),json!([])),(json!("c"),json!(0))]);
    let reversed=OriginalDictionary::capture(&json!([["a",[]],["a",false]])).unwrap();assert_eq!(reversed.named_fields()["a"],false);
}
#[test]
fn festivalclaim_r3_hashable_json_keys_follow_python_bool_integer_float_equality_without_string_collision(){
    let raw=json!([[true,"first"],[1,"second"],[1.0,"last"],["1",false],[null,0],[false,1],[0.0,2],[-0.0,3],[-1,4],[-1.0,5],[18446744073709551615u64,6],[18446744073709551616.0,7]]);
    let dictionary=OriginalDictionary::capture(&raw).unwrap();assert_eq!(dictionary.entries().len(),7);assert_eq!(dictionary.entries()[0],(json!(true),json!("last")));assert_eq!(dictionary.entries()[1],(json!("1"),json!(false)));assert_eq!(dictionary.entries()[2],(Value::Null,json!(0)));assert_eq!(dictionary.entries()[3],(json!(false),json!(3)));assert_eq!(dictionary.entries()[4],(json!(-1),json!(5)));
    assert_eq!(dictionary.named_fields().len(),1);assert_eq!(dictionary.named_fields()["1"],false);
    let tasks=json!({"festival":raw});let options=Options::parse(&json!({"do_holiday":false,"do_hook":false}),&tasks).unwrap();assert_eq!(options.original_tasks(),&tasks);assert_eq!(options.child("festival").unwrap()["1"],false);
}
#[test]
fn festivalclaim_r3_python_iterable_pair_items_accept_two_unicode_characters_and_mapping_keys(){
    let dictionary=OriginalDictionary::capture(&json!(["ab","雪火",{"x":1,"y":2},["a",0]])).unwrap();
    assert_eq!(dictionary.entries(),&[(json!("a"),json!(0)),(json!("雪"),json!("火")),(json!("x"),json!("y"))]);
}
#[test]
fn festivalclaim_r3_mapping_item_key_order_comes_from_original_bytes_and_only_validates_selected_child(){
    let raw=br#"{"festivalclaim":{"do_holiday":false,"do_hook":false},"festival":[{"z":0,"max_claim":0},["opaque",false]]}"#;
    let tasks:Value=serde_json::from_slice(raw).unwrap();let items=original_dictionary_items(raw,&tasks).unwrap();assert_eq!(items["festival"][0],json!([0,"z","max_claim"]));
    let mut source=json!({"festivalclaim":tasks["festivalclaim"],"completeTaskRows":tasks,"dictItemRows":items});let options=Options::from_source(&source).unwrap();assert_eq!(options.festival_maximum().unwrap(),60);assert_eq!(options.child("festival").unwrap()["z"],"max_claim");assert_eq!(options.original_tasks(),&tasks);
    source["dictItemRows"]["festival"][0]=json!([0,"not_original","max_claim"]);assert!(Options::from_source(&source).is_err());
    let raw=br#"{"festivalclaim":{"do_festival":false,"do_holiday":false,"do_hook":false},"festival":[{"z":0,"max_claim":0},1,{"x":1,"y":2,"z":3}]}"#;let tasks:Value=serde_json::from_slice(raw).unwrap();let items=original_dictionary_items(raw,&tasks).unwrap();
    let options=Options::from_source(&json!({"festivalclaim":tasks["festivalclaim"],"completeTaskRows":tasks,"dictItemRows":items})).unwrap();assert!(options.child("festival").is_err());assert!(!options.writes());
}
#[test]
fn festivalclaim_r3_top_nonempty_array_still_refuses_and_malformed_child_pairs_or_unhashable_keys_refuse(){
    assert!(Options::parse(&json!([["dry_run",false]]),&json!({})).is_err());
    for bad in[json!([1]),json!([["a"]]),json!([["a",1,2]]),json!(["a"]),json!(["abc"]),json!([{}]),json!([[[],1]]),json!([[{},1]]),json!(true),json!(1),json!("ab")]{
        assert!(OriginalDictionary::capture(&bad).is_err(),"{bad}");
        assert!(Options::parse(&json!({"do_holiday":false,"do_hook":false}),&json!({"festival":bad})).is_err());
    }
}
#[test]
fn festivalclaim_r3_dedicated_actclaim_routes_derive_both_ts_and_starup_and_force_do_only_for_star(){
    let rules=Rules::bundled().unwrap();
    for(bid,panel,cli,star)in[(993107,1,621,false),(990155,155,1,true),(990159,159,1,true)]{
        let catalog=Catalog::parse(&json!({"holiday_list":[{"bid":bid,"panel_type":panel,"cli_type":cli,"camp_id":7,"remain_sec":3600}]})).unwrap();let overview=json!({"holiday_list":[{"bid":bid,"can_get_num":1}]});
        let raw=json!({"actclaim":[["opaque",false]],"ts":[["dry_run",true],["opaque",0]],"starup":[["do",false],["dry_run",true],["opaque",[]]]});let options=Options::parse(&json!({"do_festival":false,"do_hook":false}),&raw).unwrap();
        let stages=rules.stages(&options,Some(&catalog),Some(&overview)).unwrap();assert_eq!(stages.len(),1);assert_eq!(stages[0].child["dry_run"],false);if star{assert_eq!(stages[0].child["do"],true);}
        for key in["ts","starup"]{let mut malformed=raw.clone();malformed[key]=json!([["a"]]);let options=Options::parse(&json!({"do_festival":false,"do_hook":false}),&malformed).unwrap();assert!(rules.stages(&options,Some(&catalog),Some(&overview)).is_err());}
        assert_eq!(options.original_tasks(),&raw);
    }
}
