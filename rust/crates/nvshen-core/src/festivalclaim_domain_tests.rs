use super::*;
fn event(bid:u32,panel:u32,cli:u32)->Event{Event{bid,camp:7,panel,cli,remain:3600,raw:json!({})}}
#[test]
fn festivalclaim_original_factory_switches_and_child_hidden_false_zero_empty_are_preserved(){
    let saved=json!({"dry_run":false,"do_festival":false,"do_holiday":false,"do_hook":false,"hidden":[]});
    let tasks=json!({"festival":{"max_claim":0,"dry_run":true,"opaque":{"empty":[],"zero":0,"flag":false}},"actclaim":{"free_pyramid":false},"hangji":{"idle_headroom":0}});
    let options=Options::parse(&saved,&tasks).unwrap();assert!(!options.writes());assert_eq!(options.saved(),&saved);assert_eq!(options.original_tasks(),&tasks);
    assert_eq!(options.child("festival").unwrap()["dry_run"],false);assert_eq!(options.child("festival").unwrap()["opaque"],tasks["festival"]["opaque"]);
    assert_eq!(options.festival_maximum().unwrap(),0);assert_eq!(options.idle_headroom().unwrap(),0);
    let default=Options::parse(&Value::Null,&json!({})).unwrap();assert!(default.writes());assert_eq!(default.festival_maximum().unwrap(),60);assert_eq!(default.idle_headroom().unwrap(),2000);
}
#[test]
fn festivalclaim_top_preview_overrides_child_dry_without_rewriting_saved_values(){
    let tasks=json!({"festival":{"dry_run":false},"actclaim":{"dry_run":false},"hangji":{"dry_run":false}});
    let options=Options::parse(&json!({"dry_run":true}),&tasks).unwrap();assert!(!options.writes());
    for key in["festival","actclaim","hangji"]{assert_eq!(options.child(key).unwrap()["dry_run"],true);}assert_eq!(options.original_tasks(),&tasks);
    for raw in[json!({"do_hook":0}),json!({"do_holiday":"false"}),json!({"dry_run":null})]{assert!(Options::parse(&raw,&tasks).is_err());}
}
#[test]
fn festivalclaim_dynamic_scope_excludes_festival_but_keeps_explicit_single_page_restrictions(){
    let mut catalog=Catalog{events:BTreeMap::new(),order:vec![93018,993105]};for bid in catalog.order.clone(){catalog.events.insert(bid,event(bid,1,1));}
    let options=Options::parse(&json!({}),&json!({"actclaim":{"pyramid_only":true,"free_pyramid":false,"future":[]}})).unwrap();
    let derived=options.holiday_options(&catalog).unwrap();assert_eq!(derived["bids"],json!([993105]));assert_eq!(derived["free_pyramid"],false);assert_eq!(derived["future"],json!([]));assert_eq!(derived["generic_only"],false);
    catalog.order.push(991027);catalog.events.insert(991027,event(991027,16,1));assert!(options.holiday_options(&catalog).is_err());
}
#[test]
fn festivalclaim_advertised_counts_order_first_but_never_exclude_unadvertised_native_pages(){
    let catalog=Catalog{events:BTreeMap::from([(1,event(1,16,1)),(2,event(2,16,1)),(3,event(3,16,1)),(93018,event(93018,1,1))]),order:vec![1,93018,2,3]};
    assert_eq!(catalog.advertised(&json!({"holiday_list":[{"bid":3,"can_get_num":1},{"bid":1,"can_get_num":0}]})).unwrap(),vec![3,1,2]);
    assert!(catalog.advertised(&json!({"holiday_list":[{"bid":9,"can_get_num":1}]})).is_err());assert!(catalog.advertised(&json!({"holiday_list":[{"bid":1,"can_get_num":0},{"bid":1,"can_get_num":0}]})).is_err());
}
#[test]
fn festivalclaim_route_priorities_require_exact_theme_identity_before_panel_or_generic(){
    let rules=Rules::bundled().unwrap();let theme=&rules.themes[0];assert_eq!(rules.route(&event(theme.holiday_id,155,theme.function_id)).unwrap(),Route::Theme{group:theme.group_id});
    assert!(rules.route(&event(theme.holiday_id+1,155,theme.function_id)).is_err());
    assert_eq!(rules.route(&event(993105,155,1)).unwrap(),Route::Starup);assert_eq!(rules.route(&event(993105,1,1)).unwrap(),Route::Pyramid);
    assert_eq!(rules.route(&event(993107,1,621)).unwrap(),Route::Monday);assert_eq!(rules.route(&event(993107,1,1)).unwrap(),Route::Generic{bid:993107});
}
#[test]
fn festivalclaim_native_readonly_routes_bind_actual_panel_cli_and_never_grant_claim_commands(){
    let rules=Rules::bundled().unwrap();assert_eq!(rules.route(&event(93208,149,40)).unwrap(),Route::NativeReadonly{bid:93208,command:30300});
    assert_eq!(rules.route(&event(997031,167,55)).unwrap(),Route::NativeReadonly{bid:997031,command:29363});assert!(rules.route(&event(93208,1,40)).is_err());
}
#[test]
fn festivalclaim_generic_recharge_page_keeps_old_earned_claims_and_zero_aim_valid(){
    let before=json!({"bid":991036,"cli_type":15,"finish":0,"aim_list":[{"aim":0,"status":1,"item_list":[{"bid":3,"num":100}]},{"aim":2,"status":3,"item_list":[]}]});
    let plans=generic_proposals(&event(991036,117,15),&before).unwrap();assert_eq!(plans.len(),1);assert_eq!(plans[0].values,json!({"bid":991036,"aim":0,"arg":0}));assert_eq!(plans[0].awards,BTreeMap::from([(3,100)]));
    assert!(generic_proposals(&event(991036,16,15),&before).is_err());let mut none=before.clone();none["bid"]=json!(991027);none["aim_list"].as_array_mut().unwrap().pop();assert!(generic_proposals(&event(991027,16,1),&none).unwrap().is_empty());
}
#[test]
fn festivalclaim_starup_never_chooses_or_locks_missing_partner_and_fixed_route_requires_one(){
    let before=json!({"end_time":100,"choose_partner_bid":0,"choose_partner_star":0,"islock":0,"award_list":[]});
    let(plans,note)=star_proposals(Route::Starup,&before,50).unwrap();assert!(plans.is_empty());assert!(note.is_some());
    let fixed=json!({"end_time":100,"partner_bid":0,"award_list":[]});assert!(star_proposals(Route::FixedStarup,&fixed,50).is_err());
}
#[test]
fn festivalclaim_free_star_reward_never_touches_paid_star_fields_and_preserves_full_before(){
    let before=json!({"end_time":100,"partner_bid":7,"award_list":[{"star":5,"free_itemid":10001,"free_num":3,"free_state":1,"buy_state":1,"chagerid":400,"own_award_list":[]}]});
    let(plans,note)=star_proposals(Route::FixedStarup,&before,50).unwrap();assert!(note.is_none());assert_eq!(plans.len(),1);assert_eq!(plans[0].command,29212);assert_eq!(plans[0].before,before);assert_eq!(plans[0].expected["award_list"][0]["buy_state"],1);
    plans[0].verify_after(&plans[0].expected,0).unwrap();let mut wrong=plans[0].expected.clone();wrong["award_list"][0]["chagerid"]=json!(401);assert!(plans[0].verify_after(&wrong,0).is_err());
}
#[test]
fn festivalclaim_diy_requires_preselected_earned_reward_and_never_selects_or_charges(){
    let before=json!({"end_time":100,"state":1,"selected_id":0,"gift_list":[{"gift_id":1,"item_bid":3,"item_num":100}]});
    let(plan,note)=diy_proposal(&before).unwrap();assert!(plan.is_none());assert!(note.is_some());let mut selected=before;selected["selected_id"]=json!(1);
    let(plan,note)=diy_proposal(&selected).unwrap();assert!(note.is_none());let plan=plan.unwrap();assert_eq!(plan.command,29368);assert_eq!(plan.values,json!({}));assert_eq!(plan.awards,BTreeMap::from([(3,100)]));
}
#[test]
fn festivalclaim_self_select_accepts_only_explicit_zero_charge_configured_choices(){
    let rules=Rules::bundled().unwrap();let config=&rules.shop["self_select"]["1"];assert_eq!(config["charge_id"],0);let(key,choices)=config["slots"].as_object().unwrap().iter().next().unwrap();let pair=choices[0].clone();
    let mut choice=json!({"1":{}});choice["1"][key]=pair.clone();let selected=rules.self_choices(&json!({"self_select_choices":choice})).unwrap();assert_eq!(selected.len(),1);
    assert!(rules.self_choices(&json!({"self_select_choices":{"01":{"1":[3,100]}}})).is_err());assert!(rules.self_choices(&json!({"self_select_choices":{"1":{"1":[3,999999]}}})).is_err());
}
#[test]
fn festivalclaim_immutable_period_and_full_target_state_are_required_after_claim(){
    let before=json!({"end_time":100,"partner_bid":7,"award_list":[{"star":5,"free_itemid":3,"free_num":100,"free_state":1}]});
    let(plans,_)=star_proposals(Route::FixedStarup,&before,1).unwrap();let plan=&plans[0];assert!(plan.verify_after(&before,1).is_err());
    let mut changed=plan.expected.clone();changed["end_time"]=json!(101);assert!(plan.verify_after(&changed,1).is_err());
}
#[test]
fn festivalclaim_actual_stage_order_keeps_independent_festival_then_dynamic_pages_then_idle(){
    let rules=Rules::bundled().unwrap();let mut catalog=Catalog{events:BTreeMap::new(),order:vec![93018,991027,993107]};
    for(bid,panel,cli)in[(93018,1,1),(991027,16,1),(993107,1,621)]{catalog.events.insert(bid,event(bid,panel,cli));}
    let options=Options::parse(&json!({}),&json!({})).unwrap();let stages=rules.stages(&options,Some(&catalog),Some(&json!({"holiday_list":[{"bid":993107,"can_get_num":1}]}))).unwrap();
    assert_eq!(stages.iter().map(|stage|stage.route).collect::<Vec<_>>(),vec![Route::Festival,Route::Monday,Route::Generic{bid:991027},Route::Generic{bid:991027},Route::Idle]);
    assert_eq!(stages[2].phase,Phase::GenericScan);assert_eq!(stages[3].phase,Phase::GenericClaims);
    catalog.events.remove(&93018);catalog.order.retain(|bid|*bid!=93018);assert!(rules.stages(&options,Some(&catalog),Some(&json!({"holiday_list":[]}))).is_err());
}
#[test]
fn festivalclaim_disabled_subchains_do_not_validate_unselected_bad_child_or_require_catalog(){
    let rules=Rules::bundled().unwrap();let options=Options::parse(&json!({"do_festival":false,"do_holiday":false,"do_hook":false}),&json!({"festival":false,"actclaim":17,"hangji":[]})).unwrap();
    assert!(rules.stages(&options,None,None).unwrap().is_empty());
}
#[test]
fn festivalclaim_monday_batch_claim_accepts_only_actual_positive_confirmed_subset(){
    let before=json!({"end_time":100,"reward_list":[{"state":1,"item_list":[{"item_id":3,"item_num":100}]},{"state":1,"item_list":[{"item_id":1,"item_num":200}]},{"state":0,"item_list":[]}]});
    let plans=monday_proposals(&before).unwrap();let mut after=before.clone();after["reward_list"][0]["state"]=json!(2);after["end_time"]=json!(99);
    assert_eq!(plans[0].settled_awards(&after,1).unwrap(),BTreeMap::from([(3,100)]));assert!(plans[0].settled_awards(&before,1).is_err());
    after["reward_list"][2]["state"]=json!(2);assert!(plans[0].settled_awards(&after,1).is_err());
}
#[test]
fn festivalclaim_theme_free_gift_subset_never_includes_paid_or_unobserved_reward(){
    let before=json!({"gift_list":[{"id":0,"price":0,"cnt":0,"limit":1,"name":"free","rewards":[{"item_id":3,"num":100}]},{"id":1,"price":6,"cnt":0,"limit":1,"name":"paid","rewards":[{"item_id":3,"num":999}]}]});
    let plan=theme_gift_proposal(3,&before).unwrap().unwrap();let mut after=before;after["gift_list"][0]["cnt"]=json!(1);
    assert_eq!(plan.settled_awards(&after,0).unwrap(),BTreeMap::from([(3,100)]));after["gift_list"][1]["cnt"]=json!(1);assert!(plan.settled_awards(&after,0).is_err());
}
fn native_fields(fields:&[crate::codec::Field],values:&Value)->Value{
    let mut object=serde_json::Map::new();for field in fields{let value=values.get(&field.name);
        let value=if field.kind=="array"{Value::Array(value.and_then(Value::as_array).unwrap_or(&vec![]).iter().map(|row|native_fields(&field.fields,row)).collect())}
            else{value.cloned().unwrap_or_else(||if field.kind=="string"{json!("")}else{json!(0)})};object.insert(field.name.clone(),value);
    }Value::Object(object)
}
fn native_page(command:u16,sequence:u64,values:Value)->Packet{
    let codec=Codec::bundled().unwrap();let value=native_fields(&codec.schema.recv[&command.to_string()],&values);let body=crate::codec::encode_fields(&codec.schema.recv[&command.to_string()],&value,0).unwrap();
    let decoded=codec.decode(command,&body).unwrap();Packet{sequence,command,body:body.into(),data:Some(decoded.data),tail:decoded.tail.into()}
}
#[test]
fn festivalclaim_canonical_claim_identity_ignores_receive_sequence_and_native_clock_resample(){
    let event=event(991027,16,1);let stage=Stage{route:Route::Generic{bid:event.bid},phase:Phase::Single,event:Some(event.clone()),child:json!({"dry_run":false})};
    let first=native_page(16603,5,json!({"bid":event.bid,"cli_type":1,"finish":1,"aim_list":[{"aim":1,"status":1,"item_list":[{"bid":3,"num":100}]}]}));
    let plan=generic_proposals(&event,first.data.as_ref().unwrap()).unwrap().remove(0);
    let before=ClaimTarget::capture(&stage,&plan,&first,&native_page(1199,6,json!({"time":100}))).unwrap();
    let mut replay=first.clone();replay.sequence=500;
    let later=ClaimTarget::capture(&stage,&plan,&replay,&native_page(1199,501,json!({"time":101}))).unwrap();
    assert_eq!(before.canonical().unwrap(),later.canonical().unwrap());assert_eq!(before.cycle().unwrap(),later.cycle().unwrap());
}
#[test]
fn festivalclaim_target_requires_full_original_native_page_and_later_real_clock_boundary(){
    let event=event(991027,16,1);let stage=Stage{route:Route::Generic{bid:event.bid},phase:Phase::Single,event:Some(event.clone()),child:json!({})};
    let packet=native_page(16603,5,json!({"bid":event.bid,"cli_type":1,"finish":1,"aim_list":[{"aim":1,"status":1,"item_list":[{"bid":3,"num":100}]}]}));
    let plan=generic_proposals(&event,packet.data.as_ref().unwrap()).unwrap().remove(0);let clock=native_page(1199,6,json!({"time":100}));
    let mut broken=packet.clone();broken.body=broken.body[..broken.body.len()-1].to_vec().into();assert!(ClaimTarget::capture(&stage,&plan,&broken,&clock).is_err());
    let mut broken=packet.clone();broken.data.as_mut().unwrap()["finish"]=json!(2);assert!(ClaimTarget::capture(&stage,&plan,&broken,&clock).is_err());
    let mut old=clock.clone();old.sequence=4;assert!(ClaimTarget::capture(&stage,&plan,&packet,&old).is_err());
}
#[test]
fn festivalclaim_same_native_page_cannot_authorize_a_different_protected_stage_or_command(){
    let event=event(991027,16,1);let stage=Stage{route:Route::Generic{bid:event.bid},phase:Phase::Single,event:Some(event.clone()),child:json!({"dry_run":false})};
    let packet=native_page(16603,5,json!({"bid":event.bid,"cli_type":1,"finish":1,"aim_list":[{"aim":1,"status":1,"item_list":[{"bid":3,"num":100}]}]}));
    let mut plan=generic_proposals(&event,packet.data.as_ref().unwrap()).unwrap().remove(0);let clock=native_page(1199,6,json!({"time":100}));
    let target=ClaimTarget::capture(&stage,&plan,&packet,&clock).unwrap();let mut other=stage.clone();other.child["dry_run"]=json!(true);assert!(target.require_stage(&other).is_err());
    plan.command=29302;assert!(ClaimTarget::capture(&stage,&plan,&packet,&clock).is_err());
}
