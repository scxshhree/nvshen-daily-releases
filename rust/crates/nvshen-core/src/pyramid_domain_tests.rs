//! Native byte/schema and complete resource invariants. UNCOMPILED/UNRUN.
use super::*;
fn defaults(fields:&[crate::codec::Field])->Value{fields.iter().map(|f|(f.name.clone(),match f.kind.as_str(){"array"=>json!([]),"string"=>json!(""),_=>json!(0)})).collect()}
fn value(command:u16,patch:Value)->Value{let mut v=defaults(&Codec::bundled().unwrap().schema.recv[&command.to_string()]);v.as_object_mut().unwrap().extend(patch.as_object().unwrap().clone());v}
fn packet(sequence:u64,command:u16,value:Value)->Packet{let codec=Codec::bundled().unwrap();let body=crate::codec::encode_fields(&codec.schema.recv[&command.to_string()],&value,0).unwrap();Packet{sequence,command,body:body.into(),tail:vec![].into(),data:Some(value)}}
fn event(camp:u32)->Value{let fields=&Codec::bundled().unwrap().schema.recv["16601"].iter().find(|f|f.name=="holiday_list").unwrap().fields;let mut v=defaults(fields);for(k,n)in [("bid",BID),("camp_id",camp),("panel_type",207),("cli_type",55),("remain_sec",3600)]{v[k]=json!(n);}v}
fn saved()->Value{json!({"pyramid_only":true,"bids":[993105],"dry_run":false,"free_pyramid":true})}
#[test]
fn pyramid_options_preserve_original_unknown_false_empty_and_scoped_semantics(){
    let value=json!({"pyramid_only":true,"bids":[993105],"free_pyramid":false,"opaque":{"x":0}});let options=Options::parse(Some(&value)).unwrap();assert!(!options.writes());assert!(options.no_query());assert_eq!(options.saved(),&value);
    let empty=Options::parse(Some(&json!({"bids":[]}))).unwrap();assert!(empty.no_query());assert!(Options::parse(Some(&json!({"bids":[993105]}))).is_ok());
    for invalid in [json!({}),json!({"free_pyramid":false}),json!({"bids":[993105,993105]}),json!({"bids":[1]}),json!({"pyramid_only":true,"free_pyramid":1}),json!({"pyramid_only":true,"generic_only":true})]{assert!(Options::parse(Some(&invalid)).is_err(),"{invalid}");}
}
#[test]
fn pyramid_daily_derivation_keeps_full_original_row_and_explicit_false(){
    let old=json!({"bids":[3],"free_pyramid":false,"dry_run":true,"opaque":{"x":0}});let copy=old.clone();let effective=daily_options(&old).unwrap();assert_eq!(old,copy);assert_eq!(effective["bids"],json!([BID]));assert_eq!(effective["free_pyramid"],false);assert_eq!(effective["dry_run"],true);assert_eq!(effective["opaque"],old["opaque"]);
    assert!(daily_options(&json!({"free_pyramid":0})).is_err());assert_eq!(daily_options(&Value::Null).unwrap()["free_pyramid"],true);
}
#[test]
fn pyramid_bundled_all_sixty_nine_camps_have_ten_nonzero_reward_slots(){let rules=Rules::bundled().unwrap();assert_eq!(rules.pools.len(),69);for camp in rules.pools.keys(){for slot in 1..=10{assert!(!rules.rewards(*camp,slot).unwrap().is_empty());}}assert_eq!(rules.rewards(260137,1).unwrap(),BTreeMap::from([(205100104,1)]));assert_eq!(rules.rewards(260137,2).unwrap(),BTreeMap::from([(3,300)]));}
#[test]
fn pyramid_catalog_rejects_duplicate_bid_multiple_pages_wrong_panel_and_closed_entry(){
    let row=event(260137);assert!(catalog(&json!({"holiday_list":[row.clone()]})).unwrap().is_some());
    assert!(catalog(&json!({"holiday_list":[row.clone(),row.clone()]})).is_err());let mut wrong=row.clone();wrong["panel_type"]=json!(208);assert!(catalog(&json!({"holiday_list":[wrong]})).is_err());
    let mut closed=row.clone();closed["remain_sec"]=json!(0);assert!(catalog(&json!({"holiday_list":[closed]})).unwrap().is_none());let mut other=row.clone();other["bid"]=json!(900000);assert!(catalog(&json!({"holiday_list":[row,other]})).is_err());
}
#[test]
fn pyramid_remaining_seconds_are_separate_from_absolute_activity_deadline(){
    let state=state(&json!({"end_time":3600,"cnt":0,"list":[]})).unwrap();let end=deadline(&json!({"status":[{"bid":BID,"code":1,"end_time":1793629077u32}]}),1793621877).unwrap();assert_eq!(state["end_time"],3600);assert_eq!(end,1793629077);
    assert!(deadline(&json!({"status":[{"bid":BID,"code":1,"end_time":100}]}),101).is_err());
}
#[test]
fn pyramid_free_count_and_unique_single_slot_require_exact_native_shape(){
    assert!(state(&json!({"end_time":3600,"cnt":1,"list":[{"id":10}]})).is_ok());
    for bad in [json!({"end_time":3600,"cnt":0,"list":[{"id":1}]}),json!({"end_time":3600,"cnt":2,"list":[{"id":1},{"id":1}]}),json!({"end_time":3600,"cnt":1,"list":[{"id":11}]}),json!({"end_time":3600,"cnt":11,"list":[]})]{assert!(state(&bad).is_err());}
}
#[test]
fn pyramid_complete_ack_bytes_and_original_schema_are_required(){
    let codec=Codec::bundled().unwrap();let plan=Plan{camp:260137,end:1793629077};let accepted=packet(1,30112,value(30112,json!({"code":1,"msg":"ok"})));assert!(ack(codec,&plan,&accepted).unwrap());
    let mut forged=accepted.clone();forged.data.as_mut().unwrap()["code"]=json!(0);assert!(ack(codec,&plan,&forged).is_err());let mut tail=accepted.clone();tail.tail=vec![1].into();assert!(ack(codec,&plan,&tail).is_err());
    assert!(!ack(codec,&plan,&packet(1,30112,value(30112,json!({"code":0,"msg":"reject"})))).unwrap());assert!(ack(codec,&plan,&packet(1,30112,value(30112,json!({"code":2,"msg":"unknown"})))).is_err());
}
#[test]
fn pyramid_holiday_requires_full_login_prefix_and_in_order_same_native_bytes(){
    let codec=Codec::bundled().unwrap();let base=Frame::capture(&packet(1,10350,json!({"holiday_assets":[{"id":700001,"val":100}]}))).unwrap();let update=Frame::capture(&packet(4,10351,json!({"holiday_assets":[{"id":700001,"val":101}]}))).unwrap();
    assert_eq!(holiday(codec,&[base.clone(),update.clone()]).unwrap()[&700001],101);assert!(holiday(codec,&[update.clone()]).is_err());assert!(holiday(codec,&[update,base]).is_err());
}
#[test]
fn pyramid_outbound_signed_wire_rejects_missing_signature_and_extra_body(){
    let codec=Codec::bundled().unwrap();assert!(outbound(codec,30112,&crate::codec::frame(30112,&[]).unwrap(),&[]).is_err());
    let unsigned=crate::codec::frame(16601,&[]).unwrap();assert_eq!(outbound(codec,16601,&unsigned,&[]).unwrap(),None);let mut extra=unsigned;extra.push(0);assert!(outbound(codec,16601,&extra,&[]).is_err());
}
#[test]
fn pyramid_equipment_push_keeps_its_real_gemstones_and_holy_attributes(){
    let codec=Codec::bundled().unwrap();let fields=&codec.schema.recv["10510"].iter().find(|f|f.name=="item_list").unwrap().fields;let mut row=defaults(fields);
    row["storage"]=json!(3);row["id"]=json!(100);row["base_id"]=json!(205100104);row["quantity"]=json!(1);row["gemstones"]=json!([{"lev":1}]);row["holy_eqm_attr"]=json!([{"pos":1,"attr_id":1,"attr_val":1}]);
    let projected=update_row(codec,10501,&row).unwrap();assert_eq!(projected["gemstones"],row["gemstones"]);assert_eq!(projected["holy_eqm_attr"],row["holy_eqm_attr"]);assert!(update_row(codec,10500,&row).is_err());
}
#[test]
fn pyramid_bag_pages_reject_missing_header_duplicate_identity_and_changed_full_metadata(){
    let codec=Codec::bundled().unwrap();let fields=&codec.schema.recv["10500"].iter().find(|f|f.name=="item_list").unwrap().fields;let mut item=defaults(fields);item["id"]=json!(1);item["base_id"]=json!(10403);item["quantity"]=json!(10);
    let first=packet(1,10500,json!({"volume":100,"open_times":0,"item_list":[item.clone()]}));let duplicate=packet(2,10504,json!({"item_list":[item.clone(),item.clone()]}));assert!(Bag::observe(codec,10500,&[first.clone(),duplicate]).is_err());
    let mut changed=item;changed["pos"]=json!(3);assert!(Bag::observe(codec,10500,&[first,packet(2,10504,json!({"item_list":[changed]}))]).is_err());assert!(Bag::observe(codec,10500,&[packet(1,10504,json!({"item_list":[]}))]).is_err());
}
#[test]
fn pyramid_free_plan_does_not_include_paid_ticket_body_or_followup_count(){let plan=Plan{camp:260137,end:1793629077};assert_eq!(plan.values(),json!({}));assert_eq!(Codec::bundled().unwrap().encode(30112,&plan.values()).unwrap(),Vec::<u8>::new());assert_eq!(Options::parse(Some(&saved())).unwrap().writes(),true);}
