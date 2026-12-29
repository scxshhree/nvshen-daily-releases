//! Independent conservation/protocol definitions, UNCOMPILED/UNRUN.
use super::*;
fn defaults(fields:&[crate::codec::Field])->Value {fields.iter().map(|f|(f.name.clone(),match f.kind.as_str(){"string"=>json!(""),"array"=>json!([]),_=>json!(0)})).collect()}
fn packet(c:u16,patch:Value,sequence:u64)->Packet {
    let codec=Codec::bundled().unwrap();let mut value=defaults(&codec.schema.recv[&c.to_string()]);value.as_object_mut().unwrap().extend(patch.as_object().unwrap().clone());
    Packet {sequence,command:c,body:crate::codec::encode_fields(&codec.schema.recv[&c.to_string()],&value,0).unwrap().into(),tail:vec![].into(),data:Some(value)}
}
fn snapshot(item:u32)->Snapshot {
    let codec=Codec::bundled().unwrap();let fields=&codec.schema.recv["10500"].iter().find(|f|f.name=="item_list").unwrap().fields;
    let mut row=defaults(fields);row["id"]=json!(801);row["base_id"]=json!(10020);row["quantity"]=json!(item);
    let bag=crate::usegift::Bag::observe(codec,&[packet(10500,json!({"volume":100,"item_list":[row]}),1)]).unwrap();
    Snapshot {role:json!({"rid":7,"srv_id":"ns_300","name":"Fixture","gid":3,"gsrv_id":"ns_300"}),
        war:json!({"result":1,"status":1,"end_time":1793622477,"guild_war_box":[{"order":1,"rid":0,"sid":"","name":"","item_id":0,"item_num":0}]}),
        dispatch:json!({"free_times":0,"coin_times":0,"order_list":[]}),
        quota:json!({"fid":1001,"max_id":1001,"count":0,"buy_count":0,"ref_time":0,"buff_lev":0,"buff_end_time":0,"info":[{"boss_id":10011,"hp":1000}],"combat_info":[]}),
        bag,assets:json!({"gold":10000,"red_gold":40,"coin":100,"lev":80}),now:1793621877}
}
#[test]
fn guildbox_options_keep_registered_defaults_hidden_false_zero_empty_and_reject_truthy_values() {
    let defaults=Options::parse(None).unwrap();assert!(defaults.claim_war&&defaults.claim_voyage);assert!(!defaults.add_buff&&!defaults.buy_count&&!defaults.dry);
    let null=Options::parse(Some(&Value::Null)).unwrap();assert!(null.claim_war&&null.claim_voyage);assert_eq!(null.saved(),&Value::Null);
    let raw=json!({"claim_war":false,"claim_voyage":false,"add_buff":false,"buy_count":false,"dry_run":false,"future":{"false":false,"zero":0,"empty":[]}});
    let options=Options::parse(Some(&raw)).unwrap();assert_eq!(options.saved(),&raw);assert!(!options.writes());
    for key in ["claim_war","claim_voyage","add_buff","buy_count","dry_run"] {for bad in [json!(0),json!(1),json!("false"),json!([]),Value::Null] {
        assert!(Options::parse(Some(&json!({(key):bad}))).is_err());}}
}
#[test]
fn guildbox_all_four_normal_purchase_tiers_use_type_zero_exact_combined_price_and_colour_breakdown() {
    let options=Options::parse(Some(&json!({"buy_count":true}))).unwrap();
    for (bought,cost) in [(0,20),(1,30),(2,40),(3,60)] {
        let mut before=snapshot(0);before.quota["buy_count"]=json!(bought);let plan=before.plan(&options,Phase::Buy).unwrap().unwrap();
        assert_eq!(plan.command(),21312);assert_eq!(plan.values(),json!({"type":0}));assert_eq!(plan.cost,cost);assert_eq!(plan.category(),"guildboss");
        let mut after=before.clone();after.quota["count"]=json!(1);after.quota["buy_count"]=json!(bought+1);after.assets["gold"]=json!(10000-cost);
        let ack=json!({"code":1,"type":0,"count":1,"buy_count":bought+1,"msg":""});let facts=confirmed(&before,&after,&plan,&ack).unwrap();assert_eq!(facts["goldSpent"],cost);assert_eq!(facts["redGoldSpent"],0);
        after.assets["gold"]=json!(10000-cost+1);assert!(confirmed(&before,&after,&plan,&ack).is_err());
        after.assets["gold"]=json!(10000-cost+5);after.assets["red_gold"]=json!(35);let mixed=confirmed(&before,&after,&plan,&ack).unwrap();assert_eq!(mixed["redGoldSpent"],5);assert_eq!(mixed["diamondSpent"],cost);
    }
    let mut before=snapshot(0);before.quota["buy_count"]=json!(4);assert!(before.plan(&options,Phase::Buy).is_err());before.quota["count"]=json!(1);assert!(before.plan(&options,Phase::Buy).unwrap().is_none());
}
#[test]
fn guildbox_buff_uses_owned_item_before_diamonds_and_exactly_one_item_without_unrelated_changes() {
    let options=Options::parse(Some(&json!({"add_buff":true}))).unwrap();let before=snapshot(2);let plan=before.plan(&options,Phase::Buff).unwrap().unwrap();assert!(plan.item);assert_eq!(plan.cost,0);
    let mut after=snapshot(1);after.quota["buff_lev"]=json!(1);after.quota["buff_end_time"]=json!(after.now+600);
    let ack=json!({"code":1,"msg":""});let facts=confirmed(&before,&after,&plan,&ack).unwrap();assert_eq!(facts["buffItemsSpent"],1);assert_eq!(facts["diamondSpent"],0);
    after.assets["gold"]=json!(9999);assert!(confirmed(&before,&after,&plan,&ack).is_err());after.assets["gold"]=json!(10000);after.bag=snapshot(0).bag;assert!(confirmed(&before,&after,&plan,&ack).is_err());
}
#[test]
fn guildbox_buff_diamond_branch_records_each_colour_and_rejects_missing_extra_or_concurrent_debits() {
    let before=snapshot(0);let options=Options::parse(Some(&json!({"add_buff":true}))).unwrap();let plan=before.plan(&options,Phase::Buff).unwrap().unwrap();assert_eq!(plan.cost,20);assert_eq!(plan.category(),"other");
    for (gold,red,accepted) in [(20,0,true),(0,20,true),(7,13,true),(0,0,false),(19,0,false),(21,0,false),(20,1,false)] {
        let mut after=before.clone();after.quota["buff_lev"]=json!(1);after.quota["buff_end_time"]=json!(after.now+600);after.assets["gold"]=json!(10000-gold);after.assets["red_gold"]=json!(40-red);
        assert_eq!(confirmed(&before,&after,&plan,&json!({"code":1})).is_ok(),accepted,"{gold}/{red}");
    }
    let mut full=before;full.quota["buff_lev"]=json!(10);assert!(full.plan(&options,Phase::Buff).unwrap().is_none());
}
#[test]
fn guildbox_acceptance_alone_never_settles_and_explicit_rejection_requires_unchanged_resource_and_domain() {
    let before=snapshot(0);let plan=before.plan(&Options::parse(Some(&json!({"buy_count":true}))).unwrap(),Phase::Buy).unwrap().unwrap();
    let ack=json!({"code":1,"type":0,"count":1,"buy_count":1});assert!(confirmed(&before,&before,&plan,&ack).is_err());
    let declined=confirmed(&before,&before,&plan,&json!({"code":0,"type":0,"count":0,"buy_count":0})).unwrap();assert_eq!(declined["done"],0);assert_eq!(declined["diamondSpent"],0);assert_eq!(declined["rejected"],true);
    assert!(confirmed(&before,&before,&plan,&json!({"code":255,"type":0,"count":0,"buy_count":0})).is_err());
    let mut after=before.clone();after.assets["gold"]=json!(9980);assert!(confirmed(&before,&after,&plan,&json!({"code":0})).is_err());
}
fn native_fixture()->(Role,Vec<Packet>,Vec<Read>) {
    let role=Role {rid:7,server_id:"ns_300".into(),name:"Fixture".into(),level:80};let state=snapshot(2);let codec=Codec::bundled().unwrap();let mut packets=Vec::new();let mut reads=Vec::new();let mut index=1u32;
    for (command,responses) in [(1199,vec![(1199,json!({"time":state.now}))]),(24220,vec![(24220,state.war)]),(21300,vec![(21300,state.quota)]),(23800,vec![(23800,state.dispatch)]),
        (10500,vec![(10500,state.bag.evidence())]),(10300,vec![(10301,state.role),(10302,state.assets)]),(1199,vec![(1199,json!({"time":state.now}))])] {
        let floor=packets.len()as u64;for(c,value)in responses {packets.push(packet(c,value,packets.len()as u64+1));}
        let body=codec.encode(command,&json!({})).unwrap();let mut wire=Vec::new();if crate::transport::needs_signature(command) {
            let signature=codec.encode(1197,&crate::transport::signing_fields(command,index,state.now)).unwrap();wire.extend(crate::codec::frame(1197,&signature).unwrap());index+=1;
        }wire.extend(crate::codec::frame(command,&body).unwrap());reads.push(Read {command,floor,through:packets.len()as u64,body,wire});
    }(role,packets,reads)
}
#[test]
fn guildbox_complete_native_read_replays_raw_frames_role_guild_and_both_schema_directions() {
    let(role,packets,reads)=native_fixture();assert!(native_snapshot(Codec::bundled().unwrap(),&role,&packets,&reads).is_ok());
    let mut wrong=role.clone();wrong.rid+=1;assert!(native_snapshot(Codec::bundled().unwrap(),&wrong,&packets,&reads).is_err());
    for (kind,index) in [("tail",1),("body",1),("data",1),("sequence",2)] {let mut changed=packets.clone();match kind {
        "tail"=>changed[index].tail=vec![0].into(),"body"=>changed[index].body=vec![0].into(),"data"=>changed[index].data=Some(json!({})),_=>changed[index].sequence+=1,
    }assert!(native_snapshot(Codec::bundled().unwrap(),&role,&changed,&reads).is_err(),"{kind}");}
    let mut codec=Codec::new(crate::PROTOCOL).unwrap();codec.schema.send.get_mut("21300").unwrap().push(crate::codec::Field {name:"extra".into(),kind:"uint8".into(),fields:vec![]});
    assert!(native_snapshot(&codec,&role,&packets,&reads).is_err());
}
fn update(command:u16,quantity:u32,sequence:u64,patch:Value)->Packet {
    let codec=Codec::bundled().unwrap();let fields=&codec.schema.recv[&command.to_string()].iter().find(|f|f.name=="item_list").unwrap().fields;
    let mut row=defaults(fields);row["storage"]=json!(1);row["id"]=json!(801);row["base_id"]=json!(10020);row["quantity"]=json!(quantity);
    row.as_object_mut().unwrap().extend(patch.as_object().unwrap().clone());packet(command,json!({"item_list":[row]}),sequence)
}
#[test]
fn guildbox_scroll_full_10512_and_10510_project_empty_extensions_and_10511_deletes_one_without_losing_native_fields() {
    for command in [10512,10510,10511] {
        let before=snapshot(if command==10511{1}else{2});let plan=before.plan(&Options::parse(Some(&json!({"add_buff":true}))).unwrap(),Phase::Buff).unwrap().unwrap();
        let mut after=snapshot(if command==10511{0}else{1});after.quota["buff_lev"]=json!(1);after.quota["buff_end_time"]=json!(after.now+600);
        if command==10511 {after.bag=crate::usegift::Bag::observe(Codec::bundled().unwrap(),&[packet(10500,json!({"volume":100,"item_list":[]}),1)]).unwrap();}
        let ack=packet(21305,json!({"code":1}),11);let delta=if command==10511 {packet(10511,json!({"item_list":[{"storage":1,"id":801,"pos":0}]}),12)}else{update(command,1,12,json!({}))};
        let facts=delivered(Codec::bundled().unwrap(),&before,&after,&plan,&ack,&[ack.clone(),delta],10).unwrap();assert_eq!(facts["buffItemsSpent"],1);
    }
}
#[test]
fn guildbox_scroll_nonempty_extensions_wrong_storage_position_duplicate_or_transient_gross_change_refuse_raw_replay() {
    let before=snapshot(3);let plan=before.plan(&Options::parse(Some(&json!({"add_buff":true}))).unwrap(),Phase::Buff).unwrap().unwrap();let mut after=snapshot(2);after.quota["buff_lev"]=json!(1);after.quota["buff_end_time"]=json!(after.now+600);
    let ack=packet(21305,json!({"code":1}),11);
    for patch in [json!({"gemstones":[{"lev":1}]}),json!({"holy_eqm_attr":[{"pos":1,"attr_id":1,"attr_val":1}]}),json!({"storage":2}),json!({"pos":99})] {
        assert!(delivered(Codec::bundled().unwrap(),&before,&after,&plan,&ack,&[ack.clone(),update(10512,2,12,patch)],10).is_err());
    }
    let delta=update(10512,2,12,json!({}));let mut duplicate=delta.data.clone().unwrap();let row=duplicate["item_list"][0].clone();duplicate["item_list"].as_array_mut().unwrap().push(row);
    assert!(delivered(Codec::bundled().unwrap(),&before,&after,&plan,&ack,&[ack.clone(),packet(10512,duplicate,12)],10).is_err());
    assert!(delivered(Codec::bundled().unwrap(),&before,&after,&plan,&ack,&[ack.clone(),update(10512,1,12,json!({})),update(10512,2,13,json!({}))],10).is_err());
}
