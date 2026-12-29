//! Original 310xx protocol/transition boundaries. UNCOMPILED/UNRUN.
use super::*;
fn fields(rows:&[crate::codec::Field])->Value{
    let mut out=serde_json::Map::new();for field in rows{out.insert(field.name.clone(),match field.kind.as_str(){"string"=>json!(""),"array"=>json!([]),_=>json!(0)});}Value::Object(out)
}
fn packet(command:u16,values:Value)->Packet{
    let codec=Codec::bundled().unwrap();let spec=&codec.schema.recv[&command.to_string()];let mut full=fields(spec);full.as_object_mut().unwrap().extend(values.as_object().unwrap().clone());
    let body=crate::codec::encode_fields(spec,&full,0).unwrap();let decoded=codec.decode(command,&body).unwrap();Packet{sequence:5,command,body:body.into(),data:Some(decoded.data),tail:decoded.tail.into()}
}
fn info()->Value{json!({"day":1,"num":2,"buy_num":0,"list":([1,2,3].into_iter().map(|id|json!({"id":id,"group":id,"boss_id":88800+id,"hp":100,"max_hp":100,"status":1,"endtime":1000})).collect::<Vec<_>>())})}
fn state(value:Value)->State{State::parse(Codec::bundled().unwrap(),&packet(31000,value),&Rules::bundled().unwrap()).unwrap()}
fn money()->Money{Money{level:120,coin:100,gold:50,red_gold:9}}
#[test]
fn bossrealm_native_rules_and_saved_zero_false_unknown_fields_preserve_normal_wrapper_semantics(){
    let rules=Rules::bundled().unwrap();assert_eq!(rules.join_level(),120);let raw=json!({"dry_run":false,"challenge":false,"claim":false,"max_fights":0,"realm":0,"future":{"zero":0,"empty":[],"flag":false}});let frozen=raw.clone();let options=Options::parse(&raw).unwrap();
    assert!(!options.writes());assert_eq!(options.max_fights,0);assert_eq!(options.realm,0);assert_eq!(raw,frozen);
    for invalid in [json!({"dry_run":0}),json!({"claim":"false"}),json!({"max_fights":3}),json!({"max_fights":true}),json!({"realm":4})]{assert!(Options::parse(&invalid).is_err());}
    let mut changed=rules.clone();changed.realms.get_mut(&2).unwrap().open_days=vec![1];assert!(changed.validate().is_err());
}
#[test]
fn bossrealm_native_31000_requires_all_realms_exact_ids_health_status_and_full_packet(){
    let rules=Rules::bundled().unwrap();let codec=Codec::bundled().unwrap();let original=packet(31000,info());assert_eq!(State::parse(codec,&original,&rules).unwrap().list.len(),3);
    for fault in ["sequence","tail","body","projection","command"]{let mut p=original.clone();match fault{"sequence"=>p.sequence=0,"tail"=>p.tail=vec![0].into(),"body"=>p.body=p.body[..p.body.len()-1].to_vec().into(),"projection"=>p.data.as_mut().unwrap()["num"]=json!(1),_=>p.command=31004};assert!(State::parse(codec,&p,&rules).is_err(),"{fault}");}
    for (field,value)in[("hp",json!(101)),("max_hp",json!(0)),("status",json!(2)),("boss_id",json!(99999)),("group",json!(3))]{let mut raw=info();raw["list"][0][field]=value;assert!(State::parse(codec,&packet(31000,raw),&rules).is_err());}
    let mut duplicate=info();duplicate["list"][1]=duplicate["list"][0].clone();assert!(State::parse(codec,&packet(31000,duplicate),&rules).is_err());
}
#[test]
fn bossrealm_native_countdown_cannot_renew_jump_or_hide_non_countdown_state_changes(){
    let old=state(info());let mut next=old.clone();for row in &mut next.list{row.endtime-=5;}assert!(old.same_state(&next,2));assert!(!old.same_state(&next,1));
    next=old.clone();next.list[0].endtime+=1;assert!(!old.same_state(&next,10));next=old.clone();next.num-=1;assert!(!old.same_state(&next,10));next=old.clone();next.day=2;assert!(!old.same_state(&next,10));
}
#[test]
fn bossrealm_native_claim_plan_precedes_fights_and_respects_open_day_wanted_zero_and_existing_counts(){
    let rules=Rules::bundled().unwrap();let mut raw=info();raw["list"][1]["hp"]=json!(0);raw["list"][1]["status"]=json!(2);let current=state(raw);let options=Options::parse(&json!({})).unwrap();
    assert_eq!(next(&current,&rules,&options,0).unwrap(),Next::Claim(Action::Claim{realm:2}));let mut no_claim=options.clone();no_claim.claim=false;
    assert_eq!(next(&current,&rules,&no_claim,0).unwrap(),Next::Fight(Action::Fight{realm:1,group:1}));no_claim.realm=3;assert_eq!(next(&current,&rules,&no_claim,0).unwrap(),Next::NoEligibleTarget);
    no_claim.realm=0;assert_eq!(next(&current,&rules,&no_claim,2).unwrap(),Next::CountLimit);no_claim.max_fights=0;assert_eq!(next(&current,&rules,&no_claim,0).unwrap(),Next::ConfiguredNoAction);
    let mut preview=options;preview.dry=true;assert_eq!(next(&current,&rules,&preview,0).unwrap(),Next::Preview);
}
#[test]
fn bossrealm_native_fight_requires_dedicated_result_count_hp_damage_and_native_idle_not_ack(){
    let rules=Rules::bundled().unwrap();let codec=Codec::bundled().unwrap();let before=state(info());let mut after=before.clone();after.num-=1;after.list[0].hp-=30;
    let action=Action::Fight{realm:1,group:1};let ack_packet=packet(31001,json!({"code":1}));assert!(ack(codec,&ack_packet,action).unwrap());let settled=packet(31005,json!({"result":0,"combat_type":111,"all_dps":30}));let idle=packet(20030,json!({"is_in_combat":0}));
    assert_eq!(verify_fight(codec,&before,&after,action,&settled,&money(),&money(),&idle,&rules,0).unwrap(),30);
    assert!(verify_fight(codec,&before,&before,action,&settled,&money(),&money(),&idle,&rules,0).is_err());
    for wrong in [packet(31005,json!({"result":1,"combat_type":9,"all_dps":30})),packet(31005,json!({"result":3,"combat_type":111,"all_dps":30}))]{assert!(verify_fight(codec,&before,&after,action,&wrong,&money(),&money(),&idle,&rules,0).is_err());}
    assert!(verify_fight(codec,&before,&after,action,&settled,&money(),&money(),&packet(20030,json!({"is_in_combat":1})),&rules,0).is_err());
}
#[test]
fn bossrealm_native_claim_needs_exact_claimed_status_and_both_reward_wallet_gains(){
    let rules=Rules::bundled().unwrap();let mut raw=info();raw["list"][0]["hp"]=json!(0);raw["list"][0]["status"]=json!(2);let before=state(raw);let mut after=before.clone();after.list[0].status=3;let original=money();let mut delivered=original.clone();delivered.coin+=1_000_000;delivered.gold+=500;
    verify_claim(&before,&after,Action::Claim{realm:1},&original,&delivered,&rules,0).unwrap();
    assert!(verify_claim(&before,&before,Action::Claim{realm:1},&original,&delivered,&rules,0).is_err());delivered.gold-=1;assert!(verify_claim(&before,&after,Action::Claim{realm:1},&original,&delivered,&rules,0).is_err());
    delivered.gold+=1;delivered.red_gold-=1;assert!(verify_claim(&before,&after,Action::Claim{realm:1},&original,&delivered,&rules,0).is_err());
}


#[test]fn bossrealm_review_daily_overlay_validates_effective_row_without_overwriting_original_false_zero_hidden(){let raw=json!({"dry_run":true,"challenge":false,"claim":false,"max_fights":0,"realm":3,"future":[false,0],"empty":[]});let daily=Options::complete_daily(&raw).unwrap();assert_eq!(daily.saved(),&raw);assert!(daily.writes());assert_eq!(daily.max_fights,2);assert_eq!(daily.realm,0);assert_eq!(daily.derived().unwrap()["future"],raw["future"]);let mut wrong=daily.derived().unwrap().clone();wrong["empty"]=json!([0]);assert!(Options::replay(&raw,Some(&wrong)).is_err());let invalid_normal=json!({"max_fights":9,"realm":7});assert!(Options::parse(&invalid_normal).is_err());assert_eq!(Options::complete_daily(&invalid_normal).unwrap().max_fights,2);}
#[test]fn bossrealm_review_real_primary_schema_preserves_native_power_and_original_backup_schema(){let codec=Codec::bundled().unwrap();let primary=&codec.schema.recv["11025"].iter().find(|field|field.name=="partners").unwrap().fields;assert!(primary.iter().any(|field|field.name=="power"));let mut row=fields(primary);row["partner_id"]=json!(1);row["bid"]=json!(10101);row["power"]=json!(999);let raw=packet(11025,json!({"sort_type":0,"num":100,"buy_num":0,"partners":[row]}));assert_eq!(raw.data.as_ref().unwrap()["partners"][0]["power"],999);assert!(codec.schema.recv["11000"].iter().find(|field|field.name=="partners").unwrap().fields.iter().any(|field|field.name=="power"));}
#[test]fn bossrealm_review_durable_control_requires_exact_real_trigger_and_unsigned_wire(){let codec=Codec::bundled().unwrap();let trigger=packet(20013,json!({"combat_type":111}));let proof=Control{trigger:trigger.sequence,command:20028,floor:6,through:6,body:vec![],wire:crate::codec::frame(20028,&[]).unwrap()};validate_control(codec,&proof,&trigger).unwrap();let mut wrong=proof.clone();wrong.command=20001;assert!(validate_control(codec,&wrong,&trigger).is_err());wrong=proof.clone();wrong.floor=4;assert!(validate_control(codec,&wrong,&trigger).is_err());wrong=proof;wrong.wire.push(0);assert!(validate_control(codec,&wrong,&trigger).is_err());assert!(validate_control(codec,&wrong,&packet(20013,json!({"combat_type":9}))).is_err());}
#[test]fn bossrealm_review_complete_public_module_keeps_typed_saved_authority_and_no_generic_writer(){assert!(crate::tasks::ENABLED.contains(&"bossrealm"));assert!(crate::plan(&["bossrealm".into()]).unwrap().runnable);assert!(crate::tasks::RewardOptions::from_saved("bossrealm",&json!({})).is_err());}


#[test]fn bossrealm_review_handshake_signed_wire_has_exact_original_fight_type(){let codec=Codec::bundled().unwrap();let trigger=packet(10957,json!({}));let body=control_body(codec,10958).unwrap();let sign=codec.encode(1197,&crate::transport::signing_fields(10958,7,100)).unwrap();let mut wire=crate::codec::frame(1197,&sign).unwrap();wire.extend(crate::codec::frame(10958,&body).unwrap());let proof=Control{trigger:trigger.sequence,command:10958,floor:6,through:6,body,wire};validate_control(codec,&proof,&trigger).unwrap();let mut foreign=proof;foreign.body=codec.encode(10958,&json!({"combat_msg":"[fight_type:9]"})).unwrap();assert!(validate_control(codec,&foreign,&trigger).is_err());}
