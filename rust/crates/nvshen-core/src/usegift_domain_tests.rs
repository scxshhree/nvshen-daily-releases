use super::*;
fn options()->Options {Options::parse(Some(&json!({"use":true,"dry_run":false,"sub_bid":17210,"sort_id":1,"max_use":3}))).unwrap()}
fn snapshot()->Snapshot {
    let items=[(945,json!({"id":945,"base_id":39158,"quantity":2,"pos":1,"future":"kept"})),
        (946,json!({"id":946,"base_id":17210,"quantity":4,"pos":2})),
        (947,json!({"id":947,"base_id":10004,"quantity":5,"pos":3}))].into_iter().collect();
    Snapshot {bag:Bag {volume:100,open_times:2,items},assets:json!({"lev":80,"gold":1000,"coin":2000})}
}
#[test]
fn usegift_options_keep_explicit_zero_false_empty_unknown_and_reject_boolean_numbers() {
    let raw=json!({"use":false,"dry_run":false,"max_use":0,"sub_bid":0,"sort_id":0,"bids":[],"future":{"keep":3}});
    let parsed=Options::parse(Some(&raw)).unwrap();assert_eq!(parsed.saved(),&raw);assert!(!parsed.writes());assert_eq!(parsed.maximum,0);assert!(parsed.bids.is_empty());
    assert!(Options::parse(None).unwrap().dry);assert!(!Options::parse(None).unwrap().use_gift);
    for invalid in [json!([]),json!(false),json!({"use":1}),json!({"dry_run":"false"}),json!({"max_use":true}),json!({"max_use":11}),
        json!({"max_use":-1}),json!({"sub_bid":true}),json!({"sort_id":"1"}),json!({"bids":null}),json!({"bids":[true]}),
        json!({"bids":[39158,39158]}),json!({"bids":[39159]})] {assert!(Options::parse(Some(&invalid)).is_err(),"{invalid}");}
}
#[test]
fn usegift_rules_require_native_identity_group_and_every_group_reward() {
    let mut value:Value=serde_json::from_str(include_str!("../../../data/usegift-rules.json")).unwrap();
    let rules=Rules::parse(&value).unwrap();assert!(rules.rewards(17211,1,80).is_err());assert!(rules.rewards(17210,0,80).is_err());
    value["gifts"]["39158"]["choices"][1]["sort_id"]=json!(1);
    let rules=Rules::parse(&value).unwrap();let rewards=rules.rewards(17210,1,80).unwrap();assert_eq!(rewards.len(),2);
    let before=snapshot();let plan=before.plan(&options(),&rules).unwrap().unwrap();
    assert_eq!(plan.values(),json!({"id":945,"quantity":1,"args":[{"name":1,"value":17210,"str":""},{"name":1,"value":17211,"str":""},{"name":2,"value":1,"str":""}]}));
    for (key,bad_value) in [("bid",json!(10004)),("num",json!(0)),("bind",json!(2)),("sex",json!(1)),("career",json!(1)),
        ("auto_open",json!(0)),("min_lev",json!(true)),("max_lev",json!(0)),("sort_id",json!(0))] {
        let mut invalid=value.clone();invalid["gifts"]["39158"]["choices"][0][key]=bad_value;assert!(Rules::parse(&invalid).is_err(),"{key}");
    }
    value["gifts"]["39158"]["choices"][0]["min_lev"]=json!(81);let rules=Rules::parse(&value).unwrap();assert!(rules.rewards(17210,1,80).is_err());
}
#[test]
fn usegift_exact_delivery_preserves_zero_instance_multiple_rewards_and_unrelated_metadata() {
    let rules=Rules::bundled().unwrap();let before=snapshot();let plan=before.plan(&options(),&rules).unwrap().unwrap();
    let mut after=before.clone();after.bag.items.get_mut(&945).unwrap()["quantity"]=json!(1);after.bag.items.get_mut(&946).unwrap()["quantity"]=json!(5);
    assert!(confirmed(&before,&after,&plan).is_ok());
    for fault in 0..8 {let mut changed=after.clone();match fault {
        0=>changed.bag.items.get_mut(&945).unwrap()["quantity"]=json!(2),1=>changed.bag.items.get_mut(&946).unwrap()["quantity"]=json!(4),
        2=>changed.bag.items.get_mut(&947).unwrap()["quantity"]=json!(4),3=>changed.bag.items.get_mut(&947).unwrap()["pos"]=json!(99),
        4=>changed.bag.volume+=1,5=>changed.assets["gold"]=json!(999),6=>changed.assets["coin"]=json!(1999),_=>changed.assets["lev"]=json!(81)}
        assert!(confirmed(&before,&changed,&plan).is_err(),"fault={fault}");
    }
    let mut last=after.clone();last.bag.items.get_mut(&945).unwrap()["quantity"]=json!(0);last.bag.items.get_mut(&946).unwrap()["quantity"]=json!(6);
    assert!(confirmed(&after,&last,&plan).is_ok());last.bag.items.remove(&945);assert!(confirmed(&after,&last,&plan).is_ok());
}
