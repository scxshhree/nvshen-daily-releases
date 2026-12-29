use super::*;
fn hero(id:u32,bid:u32,camp:u32,power:u32)->Hero{Hero{id,bid,camp,power,star:5,lev:100}}
#[test]
fn element_original_hidden_false_zero_empty_and_defaults_preserved(){
    let raw=json!({"challenge":false,"max_fight":0,"sweep":false,"max_sweep":0,"buy_count":false,"buy_limit":0,"temple":0,"skip_animation":false,"hidden":[],"future":{"x":false}});
    let options=Options::parse(Some(&raw)).unwrap();assert_eq!(options.saved(),&raw);assert!(!options.writes());assert!(!options.skip);assert_eq!(options.max_sweep,0);
    let defaults=Options::parse(None).unwrap();assert_eq!(defaults.max_sweep,10);assert!(!defaults.sweep);assert_eq!(defaults.buy_limit,0);
    assert!(Options::parse(Some(&json!({"max_fight":true}))).is_err());assert!(Options::parse(Some(&json!({"max_sweep":21}))).is_err());
}
#[test]
fn element_daily_overlay_is_exact_and_never_rewrites_original_hidden_fields(){
    let raw=json!({"skip_animation":false,"future":[],"buy_count":true,"buy_limit":8,"max_sweep":0});let mut derived=raw.clone();
    for(k,v)in Rules::bundled().unwrap().value["dailyOverlay"].as_object().unwrap(){derived[k]=v.clone();}
    let p=Options::replay(&raw,Some(&derived)).unwrap();assert!(!p.skip);assert!(!p.buy_count);assert_eq!(p.buy_limit,0);assert_eq!(p.max_sweep,10);assert_eq!(p.saved(),&raw);
    derived["future"]=json!([1]);assert!(Options::replay(&raw,Some(&derived)).is_err());
}
#[test]
fn element_minimum_camp_then_strong_fill_uses_six_unique_species(){
    let heroes=vec![hero(1,10101,1,900),hero(2,10101,1,800),hero(3,10102,1,700),hero(4,20101,2,1000),hero(5,30101,3,600),hero(6,40101,4,500),hero(7,50101,5,400)];
    let selected=select_team(&heroes,&[(1,2)]).unwrap();assert_eq!(selected.len(),6);assert_eq!(selected[0].id,1);assert_eq!(selected[1].id,3);assert_eq!(selected[2].id,4);
    assert_eq!(selected.iter().map(|h|h.bid).collect::<BTreeSet<_>>().len(),6);assert!(select_team(&heroes,&[(1,3)]).is_err());assert!(select_team(&heroes[..4],&[(1,2)]).is_err());
}
#[test]
fn element_all_native_rules_have_five_temples_twenty_groups_two_hundred_forty_stages(){
    let r=Rules::bundled().unwrap();assert_eq!(r.value["groups"].as_object().unwrap().values().map(|v|v.as_object().unwrap().len()).sum::<usize>(),240);
    assert_eq!(r.value["buy"]["1"]["cost"],50);assert_eq!(r.value["buy"]["2"]["cost"],100);assert_eq!(r.value["privilegeCost"]["6"],150);
    assert_eq!(r.value["temples"]["1"]["open_day"],json!([1,6,7]));assert_eq!(r.value["temples"]["5"]["open_day"],json!([4,6,7]));
}
#[test]
fn element_snapshot_requires_complete_five_native_temples_and_rejects_unknown_groups(){
    let r=Rules::bundled().unwrap();let mut v=json!({"day":6,"num":10,"buy_num":0,"pr_buy_num":0,"refresh_time":0,"list":(1..=5).map(|t|json!({"type":t,"group":0,"boss_id":0,"endtime":0})).collect::<Vec<_>>()});
    validate_element(&v,&r).unwrap();v["list"][0]["group"]=json!(999);v["list"][0]["endtime"]=json!(10);assert!(validate_element(&v,&r).is_err());v["list"].as_array_mut().unwrap().pop();assert!(validate_element(&v,&r).is_err());
}

#[test]
fn element_runtime_embedded_rules_share_only_immutable_validated_configuration(){
    let first=Rules::bundled().unwrap();let second=Rules::bundled().unwrap();
    assert!(std::sync::Arc::ptr_eq(&first.value,&second.value));
    let independently_parsed=Rules::parse(serde_json::from_str(include_str!("../../../data/element-native-rules.json")).unwrap()).unwrap();
    assert_eq!(first.value,independently_parsed.value);
    let mut changed=(*first.value).clone();changed["groups"]["1"]["1"]["limit"]=json!([[1,7]]);
    assert!(Rules::parse(changed).is_err());assert_eq!(first.value,Rules::bundled().unwrap().value);
}
#[test]
fn element_runtime_old_fifteen_seventeen_read_json_keeps_exact_legacy_shape(){
    for commands in [vec![1199,25000,10500,10501,10502,10503,11025,11211,11211,11211,11211,11211,20030,10300,1199],
        vec![1199,25000,10500,10501,10502,10503,11025,1199,11000,11211,11211,11211,11211,11211,20030,10300,1199]]{
        let raw:Value=Value::Array(commands.iter().enumerate().map(|(index,command)|json!({"command":command,"floor":index,"through":index+1,"body":[],"wire":[1]})).collect());
        let old:Vec<Read>=serde_json::from_value(raw.clone()).unwrap();assert!(old.iter().all(|read|read.preceding.is_empty()));
        assert_eq!(serde_json::to_value(&old).unwrap(),raw);
        let replay=snapshot_reads::ordered(&old,&commands,old.len()==17).unwrap();assert_eq!(replay.len(),old.len());
        for (item,original) in replay.iter().zip(&old){assert_eq!(item.read.floor,original.floor);assert_eq!(item.read.wire,original.wire.as_slice());}
    }
}
#[test]
fn element_runtime_auxiliary_topology_is_complete_fixed_and_never_a_business_substitute(){
    let commands=vec![1199,25000,10500,10501,10502,10503,11025,11211,11211,11211,11211,11211,20030,10300,1199];
    let mut reads:Vec<Read>=commands.iter().map(|command|Read{command:*command,floor:0,through:1,body:vec![],wire:vec![1],preceding:vec![]}).collect();
    for index in [6,7,13]{reads[index].preceding.push(ReadPart{command:1199,floor:0,through:1,body:vec![],wire:vec![1]});}
    reads[13].preceding.push(ReadPart{command:25000,floor:0,through:1,body:vec![],wire:vec![1]});
    assert_eq!(snapshot_reads::ordered(&reads,&commands,false).unwrap().len(),19);
    let mut missing=reads.clone();missing[7].preceding.clear();assert!(snapshot_reads::ordered(&missing,&commands,false).is_err());
    let mut foreign=reads.clone();foreign[6].preceding[0].command=25000;assert!(snapshot_reads::ordered(&foreign,&commands,false).is_err());
    let mut extra=reads.clone();extra[12].preceding=reads[6].preceding.clone();assert!(snapshot_reads::ordered(&extra,&commands,false).is_err());
    reads[6].command=11000;assert!(snapshot_reads::ordered(&reads,&commands,false).is_err());
}

#[test]
fn element_bound_pair_is_excluded_in_both_camp_selection_and_fill() {
    let heroes=(1..=7).map(|id|hero(id,10000+id,if id<4{1}else{2},100-id)).collect::<Vec<_>>();
    let roster=(1..=7).map(|id|(id,json!({"sp_bind":match id {1=>2,2=>1,_=>0}}))).collect();
    for need in [1,2] {
        let team=select_available_team(&heroes,&[(1,need)],Some(&roster)).unwrap();
        assert_eq!(team.iter().map(|h|h.id).collect::<Vec<_>>(),[1,3,4,5,6,7]);
    }
    assert!(select_available_team(&heroes,&[(1,3)],Some(&roster)).is_err());
    assert_eq!(select_team(&heroes,&[(1,2)]).unwrap()[1].id,2);
}
