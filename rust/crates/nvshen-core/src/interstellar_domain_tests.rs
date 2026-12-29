use super::*;
fn hero(id:u32,bid:u32,hp:u8,power:u32)->Hero{let raw=json!({"flag":0,"partner_id":id,"bid":bid,"hp_per":hp,"power":power,"lev":160,"star":10,"ext_data":[]});Hero::parse(&json!({"partners":[raw]})).unwrap().remove(0)}
#[test]
fn interstellar_original_saved_defaults_preserve_all_false_zero_null_and_unknown_source_rows(){
    for raw in[Value::Null,json!(false),json!(0),json!(""),json!([]),json!({})]{let parsed=Options::parse(Some(&raw)).unwrap();assert_eq!(parsed.saved(),&raw);assert!(parsed.fight&&parsed.skip&&parsed.claim_box&&parsed.claim_order&&parsed.next);assert_eq!((parsed.floors,parsed.rounds),(3,240));}
    let raw=json!({"do_fight":false,"skip_fight":false,"claim_box":false,"claim_order":false,"next_floor":false,"dry_run":true,"floors":2,"max_rounds":17,"max_steps":0,"form_mode":null,"use_revive":true,"unknown":{"false":false,"null":null,"raw":[]}});
    let parsed=Options::parse(Some(&raw)).unwrap();assert_eq!(parsed.saved(),&raw);assert!(!parsed.fight&&!parsed.skip&&!parsed.claim_box&&!parsed.claim_order&&!parsed.next&&parsed.dry);assert_eq!((parsed.floors,parsed.rounds),(2,17));
}
#[test]
fn interstellar_original_zero_floor_exits_before_other_unparsed_switches_but_invalid_dry_still_refuses(){
    let raw=json!({"floors":0,"max_rounds":"unread","do_fight":null,"skip_fight":0,"future":true});let value=Options::parse(Some(&raw)).unwrap();assert!(!value.writes());assert_eq!(value.saved(),&raw);
    assert!(Options::parse(Some(&json!({"floors":0,"dry_run":0}))).is_err());
    for raw in[json!({"floors":4}),json!({"floors":-1}),json!({"floors":true}),json!({"max_rounds":0}),json!({"max_rounds":501}),json!({"do_fight":1}),json!({"claim_box":null}),json!([1])]{assert!(Options::parse(Some(&raw)).is_err(),"{raw}");}
}
#[test]
fn interstellar_original_live_partial_saved_team_is_kept_and_dead_member_replacement_preserves_hallows(){
    let heroes=vec![hero(1,1001,100,100),hero(2,1002,100,999),hero(3,1003,0,1000)];
    let live=Team::parse(json!({"formation_type":11,"hallows_id":77,"pos_info":[{"pos":2,"id":1,"flag":0}]}),Some(&heroes)).unwrap();let filled=live.replacement(&heroes,160).unwrap();assert!(filled.positions.contains(&(2,1,0)));assert!(filled.positions.iter().any(|(_,id,_)|*id==2));assert_eq!(filled.positions.len(),2);assert_eq!(filled.hallows,77);
    let dead=Team::parse(json!({"formation_type":11,"hallows_id":77,"pos_info":[{"pos":2,"id":1,"flag":0},{"pos":3,"id":3,"flag":0}]}),None).unwrap();let next=dead.replacement(&heroes,160).unwrap();assert_eq!(next.hallows,77);assert!(next.positions.contains(&(2,1,0)));assert!(next.positions.iter().any(|(_,id,_)|*id==2));assert!(!next.positions.iter().any(|(_,id,_)|*id==3));
}
#[test]
fn interstellar_partner_empty_data_never_is_exhaustion_and_duplicate_species_or_unknown_member_refuses(){
    assert!(Hero::parse(&json!({"partners":[]})).unwrap().is_empty());assert!(Hero::parse(&json!({})).is_err());
    let heroes=vec![hero(1,1001,100,100),hero(2,1001,100,999)];assert!(Team::parse(json!({"formation_type":11,"hallows_id":0,"pos_info":[{"pos":1,"id":1,"flag":0},{"pos":2,"id":2,"flag":0}]}),Some(&heroes)).is_err());
    assert!(Team::parse(json!({"formation_type":11,"hallows_id":0,"pos_info":[{"pos":1,"id":99,"flag":0}]}),None).unwrap().replacement(&heroes,160).is_err());
}
#[test]
fn interstellar_real_first_maps_and_hard_map_reward_coefficients_use_exact_original_configuration(){
    let rules=Rules::bundled().unwrap();let ordinary=rules.event_rewards(710201,2001,160).unwrap();let first=rules.event_rewards(710201,1001,160).unwrap();let hard=rules.event_rewards(710201,2004,160).unwrap();assert_eq!(ordinary,first);assert_eq!(ordinary.get(&1),Some(&82400));for(id,amount)in ordinary{assert_eq!(hard[&id],amount*2);}assert_eq!(rules.skip_level(),40);
}
#[test]
fn interstellar_original_route_relic_and_power_weighted_recovery_have_genuine_choice_evidence(){
    let heroes=vec![hero(1,1001,10,1000),hero(2,1002,100,1)];let map=MapState::parse(json!({"floor":1,"map_id":1001,"line":1,"index":1,"is_can_reward":0,"is_reward":0,"tile_list":[
        {"line":1,"index":1,"evt_id":0,"combat_power":0,"is_hide":0,"is_walk":1},{"line":2,"index":2,"evt_id":710203,"combat_power":0,"is_hide":0,"is_walk":0},{"line":2,"index":4,"evt_id":3021,"combat_power":0,"is_hide":0,"is_walk":0}]})).unwrap();
    assert_eq!(choose_tile(&map,true,&heroes,6).unwrap().unwrap().event,710203);assert!(recovery_gain(map.tile(2,2).unwrap(),&heroes,6).unwrap().0>0);
    let mut raw=map.raw.clone();raw["tile_list"][2]["index"]=json!(2);raw["tile_list"][1]["index"]=json!(4);let map=MapState::parse(raw).unwrap();assert_eq!(choose_tile(&map,true,&heroes,6).unwrap().unwrap().event,3021);
}
#[test]
fn interstellar_reset_exact_six_hundred_second_boundary_and_epoch_replacement_are_not_continuations(){
    let value=json!({"update_time":1793622877u32,"look_id":1,"is_holiday":0,"list":[]});let cycle=Cycle::parse(value.clone(),1793622276).unwrap();assert!(Cycle::parse(value.clone(),1793622277).is_err());let mut next=value;next["update_time"]=json!(1793622878u32);assert!(cycle.current(&Cycle::parse(next,1793622276).unwrap(),1793622276).is_err());
}
#[test]
fn interstellar_recovery_requires_actual_hp_change_and_never_revives_unselected_dead_partner(){
    let tile=Tile::parse(json!({"line":2,"index":2,"evt_id":710203,"combat_power":0,"is_hide":0,"is_walk":0})).unwrap();
    let before=vec![hero(1,1001,10,1000),hero(2,1002,0,999)];let after=vec![hero(1,1001,40,1000),hero(2,1002,0,999)];assert!(verify_health(&before,&after,&tile,None,false).is_ok());assert!(verify_health(&before,&before,&tile,None,false).is_err());let bad=vec![hero(1,1001,40,1000),hero(2,1002,30,999)];assert!(verify_health(&before,&bad,&tile,None,false).is_err());
}
#[test]
fn interstellar_deployment_ignores_only_row_order(){
    let mut raw=serde_json::json!({"formation_type":1,"hallows_id":0,"pos_info":[
        {"pos":1,"id":11,"flag":0},{"pos":2,"id":22,"flag":0}]});
    let original=super::Team::parse(raw.clone(),None).unwrap();
    raw["pos_info"].as_array_mut().unwrap().reverse();
    assert!(original.same_deployment(&super::Team::parse(raw.clone(),None).unwrap()));
    for (field,value) in [("flag",1),("id",33),("pos",3)] {
        let mut changed=raw.clone();
        changed["pos_info"][0][field]=serde_json::json!(value);
        assert!(!original.same_deployment(&super::Team::parse(changed,None).unwrap()));
    }
    raw["pos_info"][0]["pos"]=serde_json::json!(1);
    raw["pos_info"][1]["pos"]=serde_json::json!(2);
    assert!(!original.same_deployment(&super::Team::parse(raw,None).unwrap()));
}
#[test]
fn interstellar_linked_slots(){
    let mut heroes=vec![hero(1,1001,100,10),hero(2,1002,100,999),hero(3,1003,100,500)];
    let team=Team::parse(json!({"formation_type":11,"hallows_id":77,"pos_info":[{"pos":2,"id":1,"flag":0}]}),Some(&heroes)).unwrap();
    let links=BTreeMap::from([(1,2),(2,1)]);
    let filled=team.replacement_with_links(&heroes,160,&links).unwrap();
    assert!(filled.positions.contains(&(2,1,0)));
    assert!(filled.positions.contains(&(1,3,0)));
    assert!(!filled.positions.iter().any(|&(_,id,_)|id==2));
    heroes[1].flag=1;
    heroes[1].raw["flag"]=json!(1);
    assert!(team.replacement_with_links(&heroes,160,&links).unwrap().positions.contains(&(1,2,1)));
}
