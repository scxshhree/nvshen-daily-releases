use super::*;

#[test]
fn additional_play_keeps_three_original_defaults_and_raw_false_zero_null() {
    assert!(Options::parse(Task::Chains, None).unwrap().writes());
    assert!(Options::parse(Task::Valentine, None).unwrap().writes());
    assert!(!Options::parse(Task::Totem, None).unwrap().writes());
    for raw in [
        json!(null),
        json!(false),
        json!(0),
        json!(0.0),
        json!(""),
        json!([]),
        json!({}),
    ] {
        let options = Options::parse(Task::Chains, Some(&raw)).unwrap();
        assert_eq!(options.saved(), &raw);
        assert!(options.writes());
    }
    for raw in [json!({"dry_run":"false"}), json!({"dry_run":[0]})] {
        assert!(!Options::parse(Task::Chains, Some(&raw)).unwrap().writes());
    }
    let raw =
        json!({"dry_run":false,"max_fights":0,"unknown":{"false":false,"zero":0,"null":null}});
    let options = Options::parse(Task::Valentine, Some(&raw)).unwrap();
    assert_eq!(options.saved(), &raw);
    assert!(!options.writes());
    let raw = json!({"dry_run":false,"allow_items":true,"times":0,"unknown":null});
    let options = Options::parse(Task::Totem, Some(&raw)).unwrap();
    assert_eq!(options.saved(), &raw);
    assert!(!options.writes());
}
#[test]
fn additional_play_original_cost_and_purchase_consent_are_exact() {
    assert!(Options::parse(Task::Valentine, Some(&json!({"max_buy":1}))).is_err());
    assert!(Options::parse(
        Task::Valentine,
        Some(&json!({"allow_buy":true,"max_buy":1,"max_diamonds":200}))
    )
    .is_ok());
    for raw in [
        json!({"max_fights":5}),
        json!({"max_buy":3}),
        json!({"allow_buy":1}),
        json!({"max_diamonds":401}),
    ] {
        assert!(Options::parse(Task::Valentine, Some(&raw)).is_err());
    }
    for raw in [
        json!({"times":2}),
        json!({"times":true}),
        json!({"rounds":21}),
        json!({"use_type":0}),
        json!({"max_diamonds":100001}),
    ] {
        assert!(Options::parse(Task::Totem, Some(&raw)).is_err());
    }
    assert_eq!(Plan::Buy.cost(), 200);
    assert_eq!(
        Plan::Draw {
            count: 10,
            payment: 2,
            cost: 2700
        }
        .cost(),
        2700
    );
    assert_eq!(
        Plan::Draw {
            count: 10,
            payment: 1,
            cost: 0
        }
        .item_cost(),
        Some((500098, 10))
    );
}
#[test]
fn additional_play_catalog_camp_and_exchange_boundaries_preserve_identity() {
    let entry = json!({"bid":93050,"panel_type":150,"camp_id":71017,"remain_sec":3600});
    assert!(valentine_state(&entry, &json!({"id":5,"time":2,"buy_time":2})).is_ok());
    assert!(valentine_state(&entry, &json!({"id":71017,"time":2,"buy_time":2})).is_err());
    assert!(valentine_state(&entry, &json!({"id":5,"time":5,"buy_time":2})).is_err());
    assert!(catalog_entry(
        Task::Valentine,
        &json!({"holiday_list":[entry.clone(),entry.clone()]})
    )
    .is_err());
    assert!(catalog_entry(Task::Valentine, &json!({"holiday_list":[]}))
        .unwrap()
        .is_none());
    assert_eq!(
        query_specs(Task::Chains, 5)
            .unwrap()
            .iter()
            .map(|(_, v)| v["type"].as_u64().unwrap())
            .collect::<Vec<_>>(),
        [5, 1, 2, 3, 4]
    );
    assert!(query_allowed(Task::Valentine, 0, 28802, &json!({})).is_err());
    assert!(query_allowed(Task::Valentine, 0, 20062, &json!({})).is_err());
    assert!(query_allowed(Task::Valentine, 0, 11212, &json!({})).is_err());
}
#[test]
fn additional_play_saved_valentine_formation_requires_owned_unique_powered_partners() {
    let form = json!({"type":33,"formation_type":1,"hallows_id":0,"pos_info":[{"pos":1,"id":101}]});
    assert!(claims::formation(
        &form,
        &json!({"partners":[{"partner_id":101,"bid":10001,"power":100}]})
    )
    .is_ok());
    for roster in [
        json!({"partners":[]}),
        json!({"partners":[{"partner_id":101,"bid":10001,"power":0}]}),
    ] {
        assert!(claims::formation(&form, &roster).is_err());
    }
    let mut wrong = form.clone();
    wrong["type"] = json!(39);
    assert!(claims::formation(
        &wrong,
        &json!({"partners":[{"partner_id":101,"bid":10001,"power":100}]})
    )
    .is_err());
}

#[test]fn additional_play_claim_rewards_survive_exact_tagged_plan_journal_roundtrip(){
 let plan=Plan::Claim{command:25215,values:json!({"id":1,"award_id":1}),rewards:BTreeMap::from([(28,5),(1010103,1)])};
 let raw=serde_json::to_string(&plan).unwrap();let restored:Plan=serde_json::from_str(&raw).unwrap();assert_eq!(restored,plan);assert_eq!(serde_json::to_string(&restored).unwrap(),raw);
 for rewards in[json!({"028":5}),json!({"0":1}),json!({"28":0}),json!({"4294967296":1})]{let mut value=serde_json::to_value(&plan).unwrap();value["rewards"]=rewards;assert!(serde_json::from_value::<Plan>(value).is_err());}
}
