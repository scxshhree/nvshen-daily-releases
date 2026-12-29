use super::*;
#[test]
fn saved_originals_false_zero_unknown_fields_and_plan_boundaries() {
    for task in ["exchange", "mallbuy", "mallbuy_daily"] {
        let raw =
            json!({"dry_run":true,"max_total":0,"opaque":{"false":false,"zero":0,"null":null}});
        let options = Options::for_task(task, Some(&raw)).unwrap();
        assert_eq!(options.saved()["params"], raw);
        assert!(!options.writes());
    }
    for raw in [
        json!({"items":"2:1,2:1"}),
        json!({"items":"9:3*0"}),
        json!({"items":"1:1"}),
        json!({"keep":"3:4,3:5"}),
        json!({"max_qty":true}),
        json!({"allow_diamond":"false"}),
    ] {
        assert!(Options::for_task("exchange", Some(&raw)).is_err(), "{raw}");
    }
}
#[test]
fn original_exchange_plan_event_aliases_quantities_and_order_are_exact() {
    let options=Options::for_task("exchange",Some(&json!({"items":"9:3*2，event:993066:8@3；a:2:1x4","keep":"3:5000，10450:2","types":[4]}))).unwrap();
    assert_eq!(
        options.cart,
        vec![
            ("shelf".into(), 9, 3, 2),
            ("evt".into(), 993066, 8, 3),
            ("evt".into(), 2, 1, 4)
        ]
    );
    assert_eq!(options.shops, vec![9]);
    assert_eq!(options.keep[&3], 5000);
    assert_eq!(options.keep[&10450], 2);
}
#[test]
fn original_weekly_and_daily_items_prices_currencies_and_amounts_are_pinned() {
    let rules = normal_rules().unwrap();
    let rows = list(rules, "targets").unwrap();
    assert_eq!(rows.len(), 6);
    assert_eq!(rows[0]["item_bid"], 10403);
    assert_eq!(rows[0]["discount"], 25);
    assert_eq!(rows[0]["limit_day"], 1);
    assert_eq!(rows[2]["wanted"], 2);
    assert_eq!(rows[3]["wanted"], 5);
    assert_eq!(rows[5]["wanted"], 2);
    assert_eq!(rows[4]["pay_type"], "arena_cent");
}
#[test]
fn selected_queries_never_refresh_or_query_unselected_exchange_shelves() {
    let options = Options::for_task("exchange", Some(&json!({"items":"evt:993066:8"}))).unwrap();
    let specs = query_specs(&options).unwrap();
    assert!(!specs.iter().any(|(c, _)| *c == 13403));
    assert_eq!(specs.iter().filter(|(c, _)| *c == 16660).count(), 2);
    assert!(!specs
        .iter()
        .any(|(c, _)| MUTATIONS.contains(c) || *c == 13405));
}
#[test]
fn canonical_dynamic_shelf_rejects_duplicate_identity_or_invalid_discount() {
    let value = json!({"type":9,"code":1,"msg":"","refresh_time":0,"item_list":[{"order":1,"item_id":1,"item_num":1,"pay_type":10450,"price":10,"discount":11,"has_buy":0,"limit_count":1,"limit_month":0,"limit_week":0,"limit_day":0}]});
    assert!(validate_page(13403, &value).is_err());
}

fn allocation_snapshot()->Snapshot{
 let offer=|order:u32,pay:u32,price:u32,bid:u32|json!({"order":order,"item_id":bid,"item_num":1,"pay_type":pay,"discount":0,"price":price,"limit_count":200,"limit_month":0,"limit_week":0,"limit_day":0,"has_buy":0});
 Snapshot{role:json!({}),now:1,resources:crate::crossladder::resources::Resources{wallet:json!({"coin":1000,"guild":10}),bags:BTreeMap::new()},pages:BTreeMap::from([("13403:2".into(),json!({"type":2,"refresh_time":0,"item_list":[offer(1,10,10,14001)]})),("13403:9".into(),json!({"type":9,"refresh_time":0,"item_list":[offer(1,1,10,14002)]}))]),cursor:0,weekly_count:0}
}
#[test]fn auto_exchange_prefers_original_high_surplus_ratio_and_numeric_identity_order(){let snapshot=allocation_snapshot();let options=Options::for_task("exchange",Some(&json!({"auto":true,"dry_run":false,"max_items":1,"max_qty":1,"types":[2,9]}))).unwrap();let seed=snapshot.seed(&options).unwrap();assert_eq!(seed.cart,vec![("shelf".into(),9,1,1)]);}
#[test]fn initial_exchange_allocation_shares_reserve_and_does_not_spend_later_rewards(){let mut snapshot=allocation_snapshot();snapshot.resources.wallet=json!({"coin":15,"guild":10});let options=Options::for_task("exchange",Some(&json!({"items":"9:1*2,2:1","dry_run":false,"keep":"1:5"}))).unwrap();let seed=snapshot.seed(&options).unwrap();assert_eq!(seed.cart,vec![("shelf".into(),9,1,1),("shelf".into(),2,1,1)]);snapshot.resources.wallet["coin"]=json!(1000);let plan=snapshot.plan(&options,&seed).unwrap().unwrap();assert_eq!(plan.quote.count,1);}

#[test]fn original_exchange_records_authorized_diamond_reward_income_separately_from_debit(){let mut snapshot=allocation_snapshot();snapshot.resources.wallet["gold"]=json!(100);let row=&mut snapshot.pages.get_mut("13403:9").unwrap()["item_list"][0];row["pay_type"]=json!(3);row["item_id"]=json!(3);row["item_num"]=json!(7);let options=Options::for_task("exchange",Some(&json!({"items":"9:1*2","dry_run":false,"allow_diamond":true,"max_diamonds":20}))).unwrap();let seed=snapshot.seed(&options).unwrap();let plan=snapshot.plan(&options,&seed).unwrap().unwrap();assert_eq!(plan.total,20);assert_eq!(plan.diamond_income().unwrap(),14);}
