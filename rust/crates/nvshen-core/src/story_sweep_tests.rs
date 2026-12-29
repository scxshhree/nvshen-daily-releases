use super::*;
fn defaults(fields:&[crate::codec::Field])->Value {
    Value::Object(fields.iter().map(|f|(f.name.clone(),match f.kind.as_str(){"array"=>json!([]),"string"=>json!(""),_=>json!(0)})).collect())
}
fn packet(command:u16,sequence:u64,patch:Value)->Packet {
    let codec=Codec::bundled().unwrap();let mut data=defaults(&codec.schema.recv[&command.to_string()]);
    for (key,value) in patch.as_object().unwrap(){data[key]=value.clone();}
    let body=crate::codec::encode_fields(&codec.schema.recv[&command.to_string()],&data,0).unwrap();
    Packet {command,sequence,body:body.into(),data:Some(data),tail:Vec::new().into()}
}
fn base(used:u32,stage:u32)->Value {json!({"mode":1,"chapter_id":1,"dun_id":10060,"status":2,"is_first":1,"cool_time":0,
    "max_dun_id":10050,"auto_num":used,"auto_num_max":10,"mode_list":[{"mode":1,"chapter_list":[{"chapter_id":1,"status":0,
    "dun_list":[{"dun_id":10050,"status":3,"cool_time":0,"auto_num":stage},{"dun_id":10060,"status":2,"cool_time":0,"auto_num":0}]}]}]})}
fn counters(used:u32,stage:u32)->Counters {
    let quick=packet(13006,2,json!({"auto_num":used,"auto_num_max":10})).data.unwrap();
    Counters::observe(&base(used,stage),&quick,&Rules::bundled().unwrap()).unwrap()
}
fn snapshot(used:u32,stage:u32,tickets:u32)->Snapshot {
    let codec=Codec::bundled().unwrap();let item_fields=&codec.schema.recv["10500"].iter().find(|f|f.name=="item_list").unwrap().fields;
    let mut ticket=defaults(item_fields);ticket["id"]=json!(945);ticket["base_id"]=json!(10003);ticket["quantity"]=json!(tickets);
    let mut reward=defaults(item_fields);reward["id"]=json!(946);reward["base_id"]=json!(10403);reward["quantity"]=json!(2);
    let mut bags=BTreeMap::new();
    for command in 10500..=10503 {
        let p=packet(command,3+u64::from(command-10500),json!({"volume":100,"open_times":0,"item_list":if command==10500{vec![ticket.clone(),reward.clone()]}else{vec![]}}));
        bags.insert(command,Bag::observe(codec,command,&[p]).unwrap());
    }
    let assets=packet(10302,8,json!({"lev":80,"gold":1000,"red_gold":100,"coin":1000})).data.unwrap();
    let role=packet(10301,7,json!({"rid":7,"srv_id":"ns_300","name":"Fixture","lev":80})).data.unwrap();
    Snapshot {counters:counters(used,stage),bags,assets,role,now:1793621877,cursor:9}
}
fn after(before:&Snapshot,plan:&Plan)->Snapshot {
    let rules=Rules::bundled().unwrap();let mut after=before.clone();after.counters=before.counters.advanced(plan.target,&rules).unwrap();
    if !plan.free {after.bags.get_mut(&10500).unwrap().items.get_mut(&945).unwrap()["quantity"]=json!(before.balances(&rules).unwrap()[&10003]-1);}
    after.bags.get_mut(&10500).unwrap().items.get_mut(&946).unwrap()["quantity"]=json!(4);
    after.assets["coin"]=json!(1010);after.now+=2;after.cursor=20;after
}
fn history(plan:&Plan,after:&Snapshot)->Vec<Packet> {
    vec![packet(13005,10,json!({"code":1,"dun_id":plan.target,"num":1,"items":[{"bid":1,"num":10},{"bid":10403,"num":2}]})),
        packet(10302,19,after.assets.clone())]
}
#[test]
fn original_story_config_has_all_680_stages_exact_limits_and_original_ticket_not_quick_combat_item() {
    let rules=Rules::bundled().unwrap();assert_eq!((rules.free,rules.daily,rules.per_stage,rules.ticket),(3,10,5,10003));
    assert_eq!(rules.stages.len(),680);assert!(rules.stages[&10050].boss);assert!(!rules.stages[&10060].boss);
    assert!(!rules.stages[&10020].boss);assert!(!rules.stages[&10030].boss);assert!(!rules.stages[&10040].boss);
    assert!(rules.stages[&10080].boss);assert_eq!((rules.stages[&10050].mode,rules.stages[&10050].chapter,rules.stages[&10080].mode,rules.stages[&10080].chapter),(1,1,1,1));
    assert!(!rules.name(10050).unwrap().is_empty());assert_ne!(rules.ticket,10004);
}
#[test]
fn original_sweep_options_preserve_zero_false_and_unknowns_and_refuse_boolean_numbers_before_any_sender() {
    let defaults=Options::parse(None).unwrap();assert_eq!(defaults.times,1);assert!(defaults.maximum&&defaults.dry&&!defaults.tickets);
    let saved=json!({"times":0,"use_max":false,"allow_tickets":false,"dry_run":false,"future":{"keep":3}});
    let parsed=Options::parse(Some(&saved)).unwrap();assert_eq!(parsed.times,0);assert!(!parsed.maximum&&!parsed.tickets&&!parsed.dry);assert_eq!(parsed.saved(),&saved);assert!(!parsed.writes());
    for value in [json!(false),json!([]),json!({"times":true}),json!({"times":100}),json!({"times":-1}),json!({"use_max":1}),json!({"allow_tickets":"true"}),json!({"dry_run":0})] {assert!(Options::parse(Some(&value)).is_err(),"{value}");}
}
#[test]
fn original_current_or_highest_cleared_boss_selection_and_fixed_target_caps_never_fallback_after_exhaustion() {
    let rules=Rules::bundled().unwrap();let max=Options::parse(Some(&json!({"dry_run":false,"times":99}))).unwrap();
    assert_eq!(counters(0,0).select(&max,&rules).unwrap(),Some(10050));
    let current=Options::parse(Some(&json!({"dry_run":false,"use_max":false}))).unwrap();assert_eq!(counters(0,0).select(&current,&rules).unwrap(),None);
    assert_eq!(counters(0,4).next(10050,&max,&rules).unwrap(),Some(true));assert_eq!(counters(0,5).next(10050,&max,&rules).unwrap(),None);
    assert_eq!(counters(10,0).next(10050,&max,&rules).unwrap(),None);assert_eq!(counters(3,0).next(10050,&max,&rules).unwrap(),None);
    let allowed=Options::parse(Some(&json!({"dry_run":false,"allow_tickets":true}))).unwrap();assert_eq!(counters(3,0).next(10050,&allowed,&rules).unwrap(),Some(false));
    assert!(snapshot(3,0,0).plan(10050,&allowed,&rules).unwrap().is_none());
}
#[test]
fn duplicate_unknown_wrong_mode_or_disagreeing_native_counters_never_form_a_story_plan() {
    let rules=Rules::bundled().unwrap();let original=counters(0,0);
    for mode in 0..5 {
        let mut b=original.base.clone();let mut q=original.quick.clone();
        match mode {0=>{let row=b["mode_list"][0]["chapter_list"][0]["dun_list"][0].clone();b["mode_list"][0]["chapter_list"][0]["dun_list"].as_array_mut().unwrap().push(row);},
            1=>b["mode_list"][0]["chapter_list"][0]["dun_list"][0]["dun_id"]=json!(999),2=>b["mode_list"][0]["mode"]=json!(2),
            3=>q["auto_num"]=json!(1),_=>b["mode_list"][0]["chapter_list"][0]["dun_list"][0]["auto_num"]=json!(6)}
        assert!(Counters::observe(&b,&q,&rules).is_err(),"case {mode}");
    }
}
#[test]
fn intermediate_native_gold_ticket_and_award_dips_cannot_be_hidden_by_final_refresh_or_rewards() {
    let codec=Codec::bundled().unwrap();
    for free in [true,false] {let before=snapshot(if free{0}else{3},0,10);let plan=Plan {target:10050,free};let after=after(&before,&plan);
        for kind in 0..4 {let mut frames=history(&plan,&after);let mut extra=Vec::new();
            match kind {
                0=>{let mut dip=before.assets.clone();dip["gold"]=json!(990);extra.push(packet(10302,11,dip));extra.push(packet(10302,12,before.assets.clone()));},
                1=>{extra.push(packet(10305,11,json!({"assets":[{"label":3,"val":990}]})));extra.push(packet(10305,12,json!({"assets":[{"label":3,"val":1000}]})));},
                2=>{let mut row=push_shape_native_row(10512,1,&before.bags[&10500].items[&945]);row["quantity"]=json!(8);extra.push(packet(10512,11,json!({"item_list":[row.clone()]})));row["quantity"]=json!(if free{10}else{9});extra.push(packet(10512,12,json!({"item_list":[row]})));},
                _=>{let mut added=after.assets.clone();added["coin"]=json!(1011);extra.push(packet(10302,11,added));},
            }
            frames.splice(1..1,extra);assert!(confirmed(codec,&before,&after,&plan,&frames).is_err(),"free={free} kind={kind}");
        }
    }
}
#[test]
fn attributable_same_identity_role_level_advance_requires_exact_experience_reward_and_final_role() {
    let codec=Codec::bundled().unwrap();let rules=Rules::bundled().unwrap();let mut before=snapshot(0,0,10);
    before.assets["lev"]=json!(1);before.assets["exp"]=json!(110);before.role["lev"]=json!(1);
    before.role["exp_max"]=json!(120);before.role["exp_total_nextlev"]=json!(120);
    let plan=Plan {target:10050,free:true};let mut after=after(&before,&plan);
    after.assets["lev"]=json!(2);after.assets["exp"]=json!(10);after.role["lev"]=json!(2);
    after.role["exp_max"]=json!(rules.levels[&2].maximum);after.role["exp_total_nextlev"]=json!(rules.levels[&2].total);
    let mut frames=history(&plan,&after);frames[0]=packet(13005,10,json!({"code":1,"dun_id":10050,"num":1,"items":[{"bid":1,"num":10},{"bid":10403,"num":2},{"bid":5,"num":20}]}));
    frames.insert(1,packet(10301,11,after.role.clone()));assert!(confirmed(codec,&before,&after,&plan,&frames).is_ok());
    for kind in 0..4 {let mut changed=frames.clone();let mut wrong=after.role.clone();
        match kind {0=>wrong["rid"]=json!(8),1=>wrong["name"]=json!("Foreign"),2=>wrong["exp_max"]=json!(1),_=>wrong["power"]=json!(99)}
        changed[1]=packet(10301,11,wrong);assert!(confirmed(codec,&before,&after,&plan,&changed).is_err());
    }
}
#[test]
fn native_ack_alone_cannot_settle_and_free_or_ticket_use_require_both_counters_all_rewards_and_new_full_credit() {
    let codec=Codec::bundled().unwrap();
    for free in [true,false] {
        let before=snapshot(if free{0}else{3},0,10);let plan=Plan {target:10050,free};let expected=after(&before,&plan);let native=history(&plan,&expected);
        let facts=confirmed(codec,&before,&expected,&plan,&native).unwrap();assert_eq!(facts["swept"],1);assert_eq!(facts["tickets"],u32::from(!free));assert_eq!(facts["grantsReplay"],false);
        assert!(confirmed(codec,&before,&before,&plan,&native).is_err());
        for fault in 0..5 {
            let mut changed=expected.clone();let mut frames=native.clone();
            match fault {0=>changed.counters=before.counters.clone(),1=>changed.assets["gold"]=json!(999),2=>changed.assets["red_gold"]=json!(99),
                3=>changed.bags.get_mut(&10500).unwrap().items.get_mut(&946).unwrap()["quantity"]=json!(2),_=>{frames.retain(|p|p.command!=10302);}}
            assert!(confirmed(codec,&before,&changed,&plan,&frames).is_err(),"free={free} fault={fault}");
        }
    }
}
#[test]
fn only_exact_original_code_zero_target_and_quantity_is_rejection_other_ack_shapes_stay_unknown() {
    let codec=Codec::bundled().unwrap();let plan=Plan {target:10050,free:true};
    assert!(!ack(codec,&plan,&packet(13005,10,json!({"code":0,"dun_id":10050,"num":1,"items":[]}))).unwrap());
    for value in [json!({"code":0,"dun_id":10080,"num":1}),json!({"code":1,"dun_id":10050,"num":2,"items":[{"bid":1,"num":1}]}),json!({"code":1,"dun_id":10050,"num":1,"items":[]}),json!({"code":255,"dun_id":10050,"num":1})] {
        assert!(ack(codec,&plan,&packet(13005,10,value)).is_err());
    }
    assert_eq!(plan.values(),json!({"dun_id":10050,"num":1}));
}

fn push_shape_item(command:u16,id:u32,bid:u32,quantity:u32)->Value {
    let codec=Codec::bundled().unwrap();let fields=&codec.schema.recv[&command.to_string()].iter().find(|field|field.name=="item_list").unwrap().fields;
    let mut row=defaults(fields);row["id"]=json!(id);row["base_id"]=json!(bid);row["quantity"]=json!(quantity);row["pos"]=json!(id);row
}
fn push_shape_native_row(command:u16,storage:u32,row:&Value)->Value {
    let mut native=push_shape_item(command,n(row,"id").unwrap(),n(row,"base_id").unwrap(),n(row,"quantity").unwrap());
    for (key,value) in row.as_object().unwrap() {native[key]=value.clone();}native["storage"]=json!(storage);
    native
}
fn push_shape_packet(command:u16,sequence:u64,storage:u32,row:&Value)->Packet {
    let native=push_shape_native_row(command,storage,row);
    let packet=packet(command,sequence,json!({"item_list":[native]}));
    complete_native_packet(Codec::bundled().unwrap(),&packet).unwrap();packet
}
#[test]
fn story_push_shape_ordinary_ticket_and_existing_reward_updates_match_all_three_full_page_schemas() {
    let codec=Codec::bundled().unwrap();
    for (command,storage) in [(10500,1),(10502,4),(10503,5)] {for free in [true,false] {
        let mut before=snapshot(if free{0}else{3},0,10);let plan=Plan {target:10050,free};let mut expected=after(&before,&plan);
        if command!=10500 {
            let a=before.bags.get_mut(&10500).unwrap().items.remove(&946).unwrap();before.bags.get_mut(&command).unwrap().items.insert(946,a);
            let b=expected.bags.get_mut(&10500).unwrap().items.remove(&946).unwrap();expected.bags.get_mut(&command).unwrap().items.insert(946,b);
        }
        let mut native=history(&plan,&expected);
        native.insert(1,push_shape_packet(10512,11,1,&expected.bags[&10500].items[&945]));
        native.insert(2,push_shape_packet(10512,12,storage,&expected.bags[&command].items[&946]));
        assert!(confirmed(codec,&before,&expected,&plan,&native).is_ok(),"page={command} free={free}");
        assert_eq!(before.bags[&10500].items[&945]["quantity"],10);
        assert_eq!(expected.bags[&10500].items[&945]["quantity"],if free{10}else{9});
    }}
}
#[test]
fn story_push_shape_new_ordinary_reward_addition_then_complete_full_page_keeps_exact_gross_credit() {
    let codec=Codec::bundled().unwrap();
    for (command,storage) in [(10500,1),(10502,4),(10503,5)] {
        let before=snapshot(0,0,10);let plan=Plan {target:10050,free:true};let mut expected=after(&before,&plan);
        expected.bags.get_mut(&10500).unwrap().items.get_mut(&946).unwrap()["quantity"]=json!(2);
        let new=push_shape_item(command,947,10403,2);expected.bags.get_mut(&command).unwrap().items.insert(947,new.clone());
        let mut native=history(&plan,&expected);native.insert(1,push_shape_packet(10510,11,storage,&new));
        let facts=confirmed(codec,&before,&expected,&plan,&native).unwrap();assert_eq!(facts["swept"],1);
        let mut excess=native.clone();let mut changed=new.clone();changed["quantity"]=json!(3);excess[1]=push_shape_packet(10510,11,storage,&changed);
        assert!(confirmed(codec,&before,&expected,&plan,&excess).is_err(),"extra new-stack credit must not be erased by final full page");
    }
}
#[test]
fn story_push_shape_equipment_keeps_nonempty_attributes_and_ordinary_extensions_metadata_storage_and_gross_are_strict() {
    let codec=Codec::bundled().unwrap();let mut before=snapshot(3,0,10);let plan=Plan {target:10050,free:false};
    let mut equipment=push_shape_item(10501,948,20101,1);
    equipment["gemstones"]=json!([{"lev":3}]);equipment["holy_eqm_attr"]=json!([{"pos":1,"attr_id":1,"attr_val":7}]);
    before.bags.get_mut(&10501).unwrap().items.insert(948,equipment.clone());let expected=after(&before,&plan);
    let mut positive=history(&plan,&expected);positive.insert(1,push_shape_packet(10512,11,3,&equipment));
    assert!(confirmed(codec,&before,&expected,&plan,&positive).is_ok());
    for fault in 0..7 {
        let mut native=history(&plan,&expected);let mut row=expected.bags[&10500].items[&945].clone();let mut storage=1;
        match fault {
            0=>row["gemstones"]=json!([{"lev":1}]),
            1=>row["holy_eqm_attr"]=json!([{"pos":1,"attr_id":1,"attr_val":1}]),
            2=>row["pos"]=json!(999),3=>storage=2,
            4=>{row=equipment.clone();row["gemstones"]=json!([{"lev":4}]);storage=3;},
            5=>{row=equipment.clone();row["holy_eqm_attr"][0]["attr_val"]=json!(8);storage=3;},
            _=>row["quantity"]=json!(8),
        }
        native.insert(1,push_shape_packet(10512,11,storage,&row));
        if fault==6 {native.insert(2,push_shape_packet(10512,12,1,&expected.bags[&10500].items[&945]));}
        assert!(confirmed(codec,&before,&expected,&plan,&native).is_err(),"fault={fault}");
    }
}
