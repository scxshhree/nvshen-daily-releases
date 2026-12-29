use super::*;
#[test]fn endless_original_row_keeps_false_zero_empty_and_ignored_rounds(){let saved=json!({"daily_only":false,"resume_only":true,"dry_run":true,"formation":0,"want":0,"wait_seconds":"unused","rounds":0,"hidden":false,"unknown":[]});let options=Options::parse(Some(&saved)).unwrap();assert_eq!(options.saved(),&saved);assert_eq!(options.mode,Mode::Resume);assert!(!options.writes());assert_eq!(options.wait,180);}
#[test]fn endless_falsey_saved_rows_keep_raw_bytes_semantics_and_original_defaults(){for saved in [Value::Null,json!(false),json!(0),json!(""),json!([]),json!({})]{let options=Options::parse(Some(&saved)).unwrap();assert_eq!(options.saved(),&saved);assert_eq!(options.mode,Mode::Daily);assert_eq!(Options::complete_daily(&saved).unwrap().saved(),&saved);}for saved in [json!(true),json!(1),json!("x"),json!([0])]{assert!(Options::parse(Some(&saved)).is_err());}}
#[test]fn endless_default_daily_and_exact_derived_overlay_do_not_reset_saved_hidden_values(){let original=json!({"daily_only":false,"resume_only":true,"dry_run":false,"formation":2,"wait_seconds":0,"hidden":{"v":false}});let daily=Options::complete_daily(&original).unwrap();assert_eq!(daily.saved(),&original);assert_eq!(daily.mode,Mode::Daily);assert_eq!(daily.derived().unwrap()["hidden"],original["hidden"]);let mut changed=daily.derived().unwrap().clone();changed["formation"]=json!(1);assert!(Options::replay(&original,Some(&changed)).is_err());assert_eq!(Options::parse(None).unwrap().mode,Mode::Daily);}
#[test]fn endless_original_integer_conversion_and_full_wait_limits(){for(row,wait,speed)in[(json!({"daily_only":false,"formation":" 2 ","want":3.9,"wait_seconds":0,"battle_speed":"bad"}),1,1),(json!({"daily_only":false,"wait_seconds":99999,"battle_speed":99}),7200,3)]{let value=Options::parse(Some(&row)).unwrap();assert_eq!((value.wait,value.speed),(wait,speed));}for row in [json!({"dry_run":0}),json!({"daily_only":"false"}),json!({"resume_only":0}),json!({"daily_only":false,"formation":0}),json!({"daily_only":false,"want":6})]{assert!(Options::parse(Some(&row)).is_err());}}
#[test]fn endless_saved_six_person_squad_is_not_trimmed_or_reowned(){let rows=(1..=6).map(|i|json!({"pos":i,"id":100+i})).collect::<Vec<_>>();let form=json!({"type":37,"formation_type":11,"hallows_id":900,"pos_info":rows});let team=saved_team(&form,7,"ns_300",4).unwrap();assert_eq!(team.len(),6);assert!(team.iter().all(|r|r["owner_id"]==7&&r["owner_srv_id"]=="ns_300"));let mut bad=form.clone();bad["pos_info"][5]["id"]=bad["pos_info"][0]["id"].clone();assert!(saved_team(&bad,7,"ns_300",4).is_err());bad=form;bad["pos_info"]=json!([]);assert!(saved_team(&bad,7,"ns_300",4).is_err());}
#[test]fn endless_saved_squad_type_slots_and_hallows_are_independently_checked(){let form=json!({"type":34,"formation_type":1,"hallows_id":0,"pos_info":[{"pos":1,"id":100},{"pos":2,"id":101}]});assert_eq!(saved_team(&form,7,"ns_300",1).unwrap().len(),2);for (field,value)in[("type",json!(35)),("formation_type",json!(7)),("hallows_id",json!(-1))]{let mut bad=form.clone();bad[field]=value;assert!(saved_team(&bad,7,"ns_300",1).is_err());}}
#[test]fn endless_five_person_fallback_preserves_preview_and_actual_original_bid_order(){let rules=Rules::bundled().unwrap();let bids=rules.0["partnerCamps"].as_object().unwrap().iter().filter(|(_,c)|c.as_u64()==Some(3)).take(2).map(|(id,_)|id.parse::<u32>().unwrap()).collect::<Vec<_>>();assert_eq!(bids.len(),2);let roster=json!({"partners":[{"partner_id":1,"bid":bids[0],"power":10},{"partner_id":2,"bid":bids[0],"power":900},{"partner_id":3,"bid":bids[1],"power":100}]});let preview=fallback_team(&roster,7,"ns_300",3,5,true).unwrap();let actual=fallback_team(&roster,7,"ns_300",3,5,false).unwrap();assert_eq!(preview.iter().map(|v|v["id"].clone()).collect::<Vec<_>>(),vec![json!(2),json!(3)]);assert_eq!(actual.iter().map(|v|v["id"].clone()).collect::<Vec<_>>(),vec![json!(3),json!(1)]);}
#[test]fn endless_daily_progress_requires_exact_unique_objective_and_matching_combat(){assert_eq!(daily_finish(&json!({"quest_list":[{"id":90018,"finish":2}]})).unwrap(),2);for value in [json!({"quest_list":[]}),json!({"quest_list":[{"id":90018,"finish":true}]}),json!({"quest_list":[{"id":90018,"finish":3}]}),json!({"quest_list":[{"id":90018,"finish":1},{"id":90018,"finish":1}]})]{assert!(daily_finish(&value).is_err());}assert!(combat_status(&json!({"combat_type":2,"type":0})).is_err());assert!(combat_status(&json!({"combat_type":11,"type":2})).is_err());}
#[test]fn endless_nonzero_rest_round_does_not_manufacture_a_terminal(){let value=json!({"type":5,"select_type":4,"next_type":1,"next_time":1,"current_round":490,"max_round":500,"day_pass_round":0,"new_current_round":490,"new_max_round":500,"new_day_pass_round":0,"rest_round":1});assert_eq!(selected(&value).unwrap(),Some(4));let plan=Plan{phase:Mode::Full,body:json!({}),cost:0,progress:Progress::default(),speed:3};let replay=BattleReplay::new(&plan,None);assert!(replay.settlement.is_none());}
#[test]fn endless_server_speed_unlock_keeps_level_or_vip_rules(){let rules=Rules::bundled().unwrap();assert_eq!(rules.speed(&json!({"lev":1,"vip_lev":0}),3).unwrap(),2);assert_eq!(rules.speed(&json!({"lev":50,"vip_lev":0}),3).unwrap(),3);assert_eq!(rules.speed(&json!({"lev":1,"vip_lev":99}),3).unwrap(),3);assert_eq!(rules.speed(&json!({"lev":80,"vip_lev":99}),1).unwrap(),1);}
#[test]fn endless_fresh_module_does_not_alter_existing_stonedun_time_cap(){let normal=Options::parse(Some(&json!({"daily_only":false,"wait_seconds":7200}))).unwrap();assert_eq!(normal.lifetime(),7290);assert_eq!(Options::parse(None).unwrap().lifetime(),90);let original=include_str!("stonedun_clock_scope.rs");assert!(original.contains("!(1..=180).contains(&wait_seconds)"));}

#[test]
fn endless_uncredited_requires_inactive_unchanged_zero_and_audited_rewards() {
    let mut original=Snapshot{
        daily:Some(json!({"quest_list":[{"id":90018,"finish":0,"progress":[{"value":0,"target_val":1,"finish":0}]},
            {"id":90024,"finish":0}]})),
        state:Some(json!({"type":0,"select_type":2,"next_type":3,"next_time":32000,"current_round":5,"max_round":15,
            "day_pass_round":0,"new_current_round":10,"new_max_round":20,"new_day_pass_round":0})),
        status:Some(json!({"combat_type":11,"type":0})),form:None,partners:None,partner_command:None,
        role:json!({"rid":7,"srv_id":"ns_300"}),assets:json!({"activity":35,"gold":500,"red_gold":10}),
        bags:(10500..=10503).map(|id|(id,Bag{volume:5,open_times:0,items:BTreeMap::new()})).collect(),now:1797807550};
    let mut fresh=original.clone();
    fresh.now+=200;
    fresh.state.as_mut().unwrap()["type"]=json!(2);
    {
        let mut prior=original.clone();
        prior.assets["activity"]=json!(45);
        let mut claimed=fresh.clone();
        claimed.assets["activity"]=json!(55);
        claimed.assets["gold"]=json!(530);
        claimed.daily.as_mut().unwrap()["quest_list"][0]["finish"]=json!(2);
        assert!(recheck_participation(&prior,&claimed).is_ok());
        claimed.assets["gold"]=json!(529);
        assert!(recheck_participation(&prior,&claimed).is_err());
        claimed.assets["gold"]=json!(530);
        claimed.daily.as_mut().unwrap()["quest_list"][0]["finish"]=json!(1);
        assert!(recheck_participation(&prior,&claimed).is_err());
    }
    fresh.assets["activity"]=json!(50);
    fresh.assets["gold"]=json!(530);
    assert!(recheck_daily_result(&original,&fresh,true).is_err());
    fresh.daily.as_mut().unwrap()["quest_list"][1]["finish"]=json!(2);
    let proof=recheck_daily_result(&original,&fresh,true).unwrap();
    assert_eq!(proof["participations"],0);
    assert_eq!(proof["grantsReplay"],false);
    assert!(recheck_participation(&original,&fresh).is_err());
    for index in 0..6 {
        let mut bad=fresh.clone();
        match index {
            0=>bad.status.as_mut().unwrap()["type"]=json!(1),
            1=>bad.now=original.now+179,
            2=>bad.daily.as_mut().unwrap()["quest_list"][0]["progress"][0]["value"]=json!(1),
            3=>bad.assets["gold"]=json!(499),
            4=>bad.state.as_mut().unwrap()["new_day_pass_round"]=json!(1),
            _=>bad.role["srv_id"]=json!("other"),
        }
        assert!(recheck_daily_result(&original,&bad,true).is_err());
    }
    original.status=None;
    assert!(recheck_daily_result(&original,&fresh,true).is_err());
}

#[test]
fn endless_checked_daily_needs_credit_and_preserved_inventory() {
    let state=json!({"type":0,"select_type":1,"next_type":2,"next_time":1,"current_round":1,"max_round":1,
        "day_pass_round":0,"new_current_round":1,"new_max_round":1,"new_day_pass_round":0});
    let before=Snapshot{daily:Some(json!({"quest_list":[{"id":90018,"finish":0}]})),state:Some(state),status:None,
        form:None,partners:None,partner_command:None,role:json!({"rid":7,"srv_id":"ns_300"}),assets:json!({"gold":100,"red_gold":0}),
        bags:(10500..=10503).map(|id|(id,Bag{volume:1,open_times:0,items:BTreeMap::from([(1,json!({"base_id":7,"quantity":2}))])})).collect(),now:1797807550};
    let mut after=before.clone();
    assert!(recheck_participation(&before,&after).is_err());
    after.daily.as_mut().unwrap()["quest_list"][0]["finish"]=json!(1);
    after.state.as_mut().unwrap()["type"]=json!(1);
    assert!(!same_rotation(before.state.as_ref().unwrap(),after.state.as_ref().unwrap(),false));
    let mut other=after.clone();other.state.as_mut().unwrap()["type"]=json!(2);
    assert!(recheck_participation(&before,&other).is_err());
    let checked=recheck_participation(&before,&after).unwrap();
    assert_eq!(checked["participations"],1);assert_eq!(checked["settlements"],0);
    for n in 0..5 {let mut changed=after.clone();match n {
        0=>changed.role["rid"]=json!(8),1=>changed.now+=86400,2=>changed.assets["gold"]=json!(99),
        3=>changed.state.as_mut().unwrap()["select_type"]=json!(2),_=>changed.bags.get_mut(&10500).unwrap().items.clear()}
        assert!(recheck_participation(&before,&changed).is_err());}
}
