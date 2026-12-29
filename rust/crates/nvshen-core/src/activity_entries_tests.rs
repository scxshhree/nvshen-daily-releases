use super::*;
#[test]
fn activity_preview_requested_bids_only_narrow_saved_scope() {
    let make = |raw: Value, bids: Value| json!({
        "activityEntry": "actclaim",
        "completeTaskRows": { "actclaim": raw },
        "activityPreview": true,
        "activityPreviewBids": bids,
    });
    let raw = json!({"bids":[1,2],"dry_run":false,"opaque":0});
    let options = Options::from_source(&make(raw.clone(), json!([2,3]))).unwrap();
    assert_eq!(options.bids, Some(vec![2]));
    assert_eq!(options.raw, raw);
    assert!(!options.writes());
    for (raw, bids) in [
        (raw.clone(), json!([3])),
        (raw.clone(), json!([])),
        (json!({"bids":[]}), json!([1])),
        (json!({"pyramid_only":true}), json!([1])),
        (json!({"generic_only":true,"bids":[1]}), json!([2])),
    ] {
        assert!(Options::from_source(&make(raw, bids)).unwrap().no_query());
    }
    assert_eq!(Options::from_source(&make(json!({"bids":null,"dry_run":true}), json!([7])))
        .unwrap().bids, Some(vec![7]));
    for invalid in [json!([1,1]), json!([0]), json!([1,"2"]), json!((1..=5001).collect::<Vec<u32>>())] {
        assert!(Options::from_source(&make(raw.clone(), invalid)).is_err());
    }
    let mut source = make(raw, json!([1]));
    source.as_object_mut().unwrap().remove("activityPreview");
    assert!(Options::from_source(&source).is_err());
}
#[test]
fn manual_activity_tier_requires_an_explicit_single_preview_and_confirmed_level() {
    let mut source=json!({"activityEntry":"actclaim","completeTaskRows":{"actclaim":{
        "bids":[97006,97060],"activityManualTier":{"bid":97006,"aim":1}
    }}});
    assert!(Options::from_source(&source).unwrap().manual_tier.is_none());
    source["activityManualTier"]=json!({"bid":97060,"aim":1});
    assert!(Options::from_source(&source).is_err());
    source["activityPreview"]=json!(true);
    source["activityPreviewBids"]=json!([97006,97060]);
    assert!(Options::from_source(&source).is_err());
    source["activityPreviewBids"]=json!([97060]);
    let preview=Options::from_source(&source).unwrap();
    assert!(preview.dry);
    assert_eq!(preview.manual_tier,Some(ManualActivityTier{bid:97060,aim:1}));
    source.as_object_mut().unwrap().remove("activityPreview");
    source.as_object_mut().unwrap().remove("activityPreviewBids");
    source["activitySelection"]=json!([97060]);
    assert!(Options::from_source(&source).is_err());
    source["activityManualLevel"]=json!(168);
    let options=activity::Options::from_source(&source).unwrap();
    let catalog=activity::Catalog::parse(&json!({"holiday_list":[{
        "bid":97060,"camp_id":1,"panel_type":106,"cli_type":54,"remain_sec":600
    }]})).unwrap();
    let rules=activity::Rules::bundled().unwrap();
    let event=&catalog.events[&97060];
    assert_eq!(rules.route(event).unwrap(),Route::Generic{bid:97060});
    let stages=rules.stages(&options,Some(&catalog),None).unwrap();
    assert_eq!(stages.len(),1);
    assert_eq!(stages[0].route,Route::ManualTier{bid:97060,aim:1});
    assert_eq!(stages[0].child["manualLevel"],168);
    assert!(stages[0].manual_proposals(&json!({"holiday_lev":169})).is_err());
}
fn page()->Value{json!({"end_time":1000,"choose_partner_bid":0,"choose_partner_star":0,"islock":0,"award_list":[{"star":5,"free_state":1,"free_itemid":3,"free_num":5}]})}
#[test]fn activity_entries_defaults_false_zero_unknown_and_exact_scopes(){let raw=json!({"do":false,"dry_run":false,"partner_id":0,"opaque":{"false":false,"zero":0,"null":null}});let options=Options::parse("starup",Some(&raw)).unwrap();assert!(options.dry);assert_eq!(options.raw,raw);assert!(Options::parse("starup",None).unwrap().dry);for raw in[json!({"bids":[]}),json!({"bids":[1,2],"opaque":false})]{let options=Options::parse("actclaim",Some(&raw)).unwrap();assert_eq!(options.raw,raw);}for raw in[json!(false),json!(0),json!(""),json!([]),json!({"bids":[1,1]}),json!({"bids":[0]}),json!({"generic_only":true}),json!({"bids":[1,2],"pyramid_only":true}),json!({"bids":[1],"native_charge_only":true})]{assert!(Options::parse("actclaim",Some(&raw)).is_err());}}
#[test]fn activity_entries_starup_uses_requested_partner_or_original_first_and_never_switches_existing_choice(){let choices=json!({"code":1,"partner_list":[{"partner_id":101,"partner_baseid":1001,"partner_star":5,"partner_lev":80},{"partner_id":102,"partner_baseid":1002,"partner_star":5,"partner_lev":80}]});for(requested,target)in[(0,101),(102,102)]{let child=json!({"do":true,"dry_run":false,"partner_id":requested,"standalone_starup":true});let plans=star_plans(&page(),&child,Some(&choices),100).unwrap().0;assert_eq!(plans.len(),1);assert!(plans[0].setup);assert_eq!(plans[0].command,29202);assert_eq!(plans[0].values["partner_id"],target);assert!(plans[0].awards.is_empty());}let mut chosen=page();chosen["choose_partner_bid"]=json!(1001);let plans=star_plans(&chosen,&json!({"do":true,"dry_run":false,"partner_id":102,"standalone_starup":true}),None,100).unwrap().0;assert_eq!(plans[0].command,29203);assert_eq!(plans[0].expected["choose_partner_bid"],1001);}
#[test]fn activity_entries_setup_after_rejects_wrong_partner_lock_expiry_and_previous_claim_regression(){let choices=json!({"code":1,"partner_list":[{"partner_id":101,"partner_baseid":1001,"partner_star":5,"partner_lev":80}]});let plan=star_plans(&page(),&json!({"do":true,"dry_run":false,"standalone_starup":true}),Some(&choices),100).unwrap().0.remove(0);assert!(setup_after(&plan,&plan.expected).is_ok());for(key,value)in[("choose_partner_bid",json!(1002)),("islock",json!(1)),("end_time",json!(1001))]{let mut changed=plan.expected.clone();changed[key]=value;assert!(setup_after(&plan,&changed).is_err());}}
#[test]fn activity_entries_existing_actclaim_starup_remains_manual_without_setup(){let mut selected=page();selected["choose_partner_bid"]=json!(1001);assert!(star_plans(&selected,&json!({}),None,100).unwrap().0.is_empty());let mut locked=selected;locked["islock"]=json!(1);assert_eq!(star_plans(&locked,&json!({}),None,100).unwrap().0[0].command,29204);assert!(star_plans(&page(),&json!({"standalone_starup":true}),None,1001).unwrap().0.is_empty());}
#[test]fn activity_entries_saved_unknown_marker_is_preserved_but_never_becomes_actclaim_setup_authority(){let source=json!({"activityEntry":"actclaim","festivalclaim":null,"completeTaskRows":{"actclaim":{"dry_run":false},"starup":{"do":false,"dry_run":false,"standalone_starup":true,"opaque":0}}});let options=crate::festivalclaim::Options::from_source(&source).unwrap();let child=options.child("starup").unwrap();assert!(child.get("standalone_starup").is_none());assert_eq!(options.original_tasks()["starup"]["standalone_starup"],true);assert_eq!(options.original_tasks()["starup"]["do"],false);assert!(star_plans(&page(),&child,None,100).unwrap().0.is_empty());let ordinary=crate::festivalclaim::Options::parse(&json!({"do_festival":false,"do_holiday":true,"do_hook":false}),&source["completeTaskRows"]).unwrap();assert!(ordinary.child("starup").unwrap().get("standalone_starup").is_none());}
