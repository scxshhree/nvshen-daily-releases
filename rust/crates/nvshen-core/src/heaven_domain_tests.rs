use super::*;
#[test]
fn heaven_daily_clock_gap_accepts_only_complete_unrelated_pushes() {
    let codec=Codec::bundled().unwrap();
    let options=Options::complete_daily(&json!({})).unwrap();
    let now=1797823931u32;
    let packet=|sequence,command:u16,value:Value| {
        let fields=&codec.schema.recv[&command.to_string()];
        let mut full=json!({});
        for f in fields {
            full[&f.name]=match f.kind.as_str() {"array"=>json!([]),"string"=>json!(""),_=>json!(0)};
        }
        full.as_object_mut().unwrap().extend(value.as_object().unwrap().clone());
        let body=crate::codec::encode_fields(fields,&full,0).unwrap();
        let decoded=codec.decode(command,&body).unwrap();
        Packet{sequence,command,body:body.into(),data:Some(decoded.data),tail:decoded.tail.into()}
    };
    let mut packets=vec![packet(1,1199,json!({"time":now})),packet(2,25200,json!({})),
        packet(3,25219,json!({})),packet(4,13017,json!({})),packet(5,1199,json!({"time":now+5}))];
    let reads=[1199u16,25200,25219,1199].into_iter().enumerate().map(|(i,command)| {
        let floor=[0,1,2,4][i];
        let body=codec.encode(command,&json!({})).unwrap();
        let header=crate::transport::signing_fields(command,i as u32+1,if i==3 {now+5}else{now});
        let mut wire=crate::codec::frame(1197,&codec.encode(1197,&header).unwrap()).unwrap();
        wire.extend(crate::codec::frame(command,&body).unwrap());
        Read{command,floor,through:floor+1,wire,body}
    }).collect::<Vec<_>>();
    assert_eq!(daily_empty_at(codec,&packets,&reads,&options).unwrap(),Some(now+5));
    packets[3]=packet(4,25219,json!({}));
    assert!(daily_empty_at(codec,&packets,&reads,&options).is_err());
    packets.remove(3);
    assert!(daily_empty_at(codec,&packets,&reads,&options).is_err());
}
#[test]
fn heaven_daily_empty_never_hides_an_available_action() {
    let options=Options::complete_daily(&json!({})).unwrap();
    let rules=Rules::bundled().unwrap();
    let mut h=state(&json!({"count":0,"buy_count":0,"max_dun_id":0,"chapter_info":[
        {"id":1,"all_star":30,"is_finish":2,"award_info":[{"id":1,"flag":2},{"id":2,"flag":2},{"id":3,"flag":2}]}
    ]}),rules).unwrap();
    let mut p=prayer(&empty_prayer(),rules).unwrap();
    for g in p["recruit_list"].as_array_mut().unwrap() {g["free_times"]=json!(0);}
    assert!(daily_empty(&h,&p,&options).unwrap());
    h["count"]=json!(1);
    assert!(!daily_empty(&h,&p,&options).unwrap());
    h["count"]=json!(0);
    h["chapter_info"][0]["award_info"][1]["flag"]=json!(1);
    assert!(!daily_empty(&h,&p,&options).unwrap());
    h["chapter_info"][0]["award_info"][1]["flag"]=json!(2);
    p["recruit_list"][1]["free_times"]=json!(1);
    assert!(!daily_empty(&h,&p,&options).unwrap());
    p["recruit_list"][1]["free_times"]=json!(0);
    p["recruit_list"][0]["all_award_count"]=rules.0["prayerAwards"]["1"]["1"]["threshold"].clone();
    assert!(!daily_empty(&h,&p,&options).unwrap());
}
#[test]
fn original_false_zero_hidden_rows_remain_exact(){let saved=json!({"claim":false,"claim_progress":false,"free_draw":false,"sweep":false,"max_claim":0,"max_draw":0,"max_sweep":0,"claim_award":false,"hidden":{"v":0},"unknown":[]});
    let options=Options::parse(Some(&saved)).unwrap();assert_eq!(options.saved(),&saved);assert!(!options.writes());assert_eq!((options.max_claim,options.max_draw,options.max_sweep),(0,0,0));}
#[test]
fn daily_uses_exact_original_overlay_and_preserves_hidden_caps(){let rules=Rules::bundled().unwrap();let saved=json!({"max_claim":0,"max_draw":0,"claim_progress":false,"claim_award":false,"hidden":[0,false]});let mut derived=saved.clone();
    for(k,v)in rules.0["dailyOverlay"].as_object().unwrap(){derived[k]=v.clone();}let options=Options::replay(&saved,Some(&derived)).unwrap();assert_eq!(options.saved(),&saved);assert_eq!(options.max_sweep,4);assert!(!options.progress);assert_eq!(options.max_claim,0);
    let mut foreign=derived.clone();foreign["hidden"]=json!([1,false]);assert!(Options::replay(&saved,Some(&foreign)).is_err());foreign=derived;foreign["max_sweep"]=json!(3);assert!(Options::replay(&saved,Some(&foreign)).is_err());}
#[test]
fn normal_defaults_and_original_buy_challenge_refusal(){let options=Options::parse(None).unwrap();assert_eq!((options.max_claim,options.max_draw,options.max_sweep),(144,2,3));assert!(!options.sweep);assert!(options.claim&&options.progress&&options.draw);
    for row in [json!({"buy_count":true}),json!({"do_challenge":true}),json!({"max_claim":201}),json!({"max_draw":7}),json!({"max_sweep":21}),json!({"sweep":0})]{assert!(Options::parse(Some(&row)).is_err());}
    assert!(Options::parse(Some(&json!({"dry_run":true,"buy_count":true,"do_challenge":true}))).unwrap().dry);}
#[test]
fn exact_four_command_identities_and_zero_cost(){for(phase,command,request)in[(Phase::Chapter,25215,json!({"id":1,"award_id":2})),(Phase::Progress,25231,json!({"group_id":2,"id":2})),(Phase::Draw,25217,json!({"group_id":2,"times":1,"recruit_type":1})),(Phase::Sweep,25208,json!({"id":1,"order_id":2}))]{let plan=Plan{phase,chapter:1,id:2,group:2,cost:0,rewards:BTreeMap::new(),progress:Progress::default()};assert_eq!(plan.command(),command);assert_eq!(plan.values(),request);assert!(plan.clock_valid(1));}}
fn empty_prayer()->Value{json!({"recruit_list":[{"group_id":1,"free_times":1,"reset_time":0,"baodi_count":10,"lucky_holy_eqm":[],"all_award_count":0,"do_awards":[],"day_count":0,"is_open":1},{"group_id":2,"free_times":1,"reset_time":0,"baodi_count":10,"lucky_holy_eqm":[],"all_award_count":0,"do_awards":[],"day_count":0,"is_open":1}]})}
#[test]
fn complete_state_validation_rejects_unknown_duplicate_and_false_star(){let rules=Rules::bundled().unwrap();let valid=json!({"count":2,"buy_count":0,"max_dun_id":0,"chapter_info":[{"id":1,"all_star":30,"is_finish":2,"award_info":[{"id":1,"flag":1},{"id":2,"flag":2},{"id":3,"flag":1}]}]});assert!(state(&valid,&rules).is_ok());
    let mut bad=valid.clone();bad["count"]=json!(5);assert!(state(&bad,&rules).is_err());bad=valid.clone();bad["chapter_info"][0]["award_info"][1]["id"]=json!(1);assert!(state(&bad,&rules).is_err());bad=valid;bad["chapter_info"][0]["all_star"]=json!(9);assert!(state(&bad,&rules).is_err());}
#[test]
fn prayer_exact_shared_daily_cooldown_has_no_invented_day_count(){let rules=Rules::bundled().unwrap();let before=Snapshot{heaven:json!({}),prayer:prayer(&empty_prayer(),&rules).unwrap(),role:json!({}),assets:json!({}),bags:BTreeMap::new(),details:BTreeMap::new(),now:1794614400};
    let mut after=before.clone();after.prayer["recruit_list"][1]["free_times"]=json!(0);after.prayer["recruit_list"][1]["all_award_count"]=json!(1);after.prayer["recruit_list"][1]["baodi_count"]=json!(9);
    let plan=Plan{phase:Phase::Draw,chapter:0,id:0,group:2,cost:0,rewards:BTreeMap::new(),progress:Progress::default()};assert_eq!(expected_prayer(&before,&plan,&after).unwrap(),after.prayer);
    let midnight=((u64::from(before.now)+28800)/86400+1)*86400-28800;after.prayer["recruit_list"][0]["free_times"]=json!(0);for row in after.prayer["recruit_list"].as_array_mut().unwrap(){row["reset_time"]=json!(midnight);}assert_eq!(expected_prayer(&before,&plan,&after).unwrap(),after.prayer);
    after.prayer["recruit_list"][1]["day_count"]=json!(1);assert_ne!(expected_prayer(&before,&plan,&after).unwrap(),after.prayer);}
#[test]
fn prayer_progress_cycle_reset_is_exact(){let rules=Rules::bundled().unwrap();let mut value=empty_prayer();value["recruit_list"][0]["all_award_count"]=json!(201);value["recruit_list"][0]["do_awards"]=json!([{"award_id":1},{"award_id":2},{"award_id":3}]);let before=Snapshot{heaven:json!({}),prayer:prayer(&value,&rules).unwrap(),role:json!({}),assets:json!({}),bags:BTreeMap::new(),details:BTreeMap::new(),now:1};
    let plan=Plan{phase:Phase::Progress,chapter:0,id:4,group:1,cost:0,rewards:BTreeMap::new(),progress:Progress::default()};let after=expected_prayer(&before,&plan,&before).unwrap();assert_eq!(after["recruit_list"][0]["all_award_count"],1);assert_eq!(after["recruit_list"][0]["do_awards"],json!([]));}

#[test]
fn chapter_and_sweep_preserve_the_whole_prayer_without_group_zero_lookup(){let rules=Rules::bundled().unwrap();let snapshot=Snapshot{heaven:json!({}),prayer:prayer(&empty_prayer(),&rules).unwrap(),role:json!({}),assets:json!({}),bags:BTreeMap::new(),details:BTreeMap::new(),now:1};
    for phase in [Phase::Chapter,Phase::Sweep]{let plan=Plan{phase,chapter:1,id:1,group:0,cost:0,rewards:BTreeMap::new(),progress:Progress::default()};assert_eq!(expected_prayer(&snapshot,&plan,&snapshot).unwrap(),snapshot.prayer);}}
#[test]
fn complete_daily_disables_original_unreachable_challenge_and_buy_without_editing_hidden_fields(){let saved=json!({"do_challenge":true,"buy_count":true,"max_claim":0,"max_draw":0,"claim_progress":false,"unknown":[0,false]});
    assert!(Options::parse(Some(&saved)).is_err());let daily=Options::complete_daily(&saved).unwrap();assert_eq!(daily.saved(),&saved);assert_eq!(daily.max_sweep,4);assert_eq!(daily.derived().unwrap()["buy_count"],false);assert_eq!(daily.derived().unwrap()["unknown"],json!([0,false]));}

#[test]fn ruins_claim_award_is_independent_of_the_saved_heaven_claim(){let saved=json!({"claim":true,"claim_award":false,"claim_progress":false,"free_draw":false,"sweep":false,"unknown":[false,0],"max_claim":0});let options=Options::parse_for_route(Some(&saved),Route::Ruins).unwrap();assert_eq!(options.saved(),&saved);assert_eq!(options.route(),Route::Ruins);assert!(!options.claim);assert!(!options.writes());let heaven=Options::parse(Some(&json!({"claim":false,"claim_award":true,"claim_progress":false,"free_draw":false,"sweep":false}))).unwrap();assert!(!heaven.claim);assert_eq!(heaven.route(),Route::Heaven);}
#[test]fn ruins_default_flags_caps_and_zero_hidden_values_keep_original_row(){let saved=json!({"claim":false,"claim_award":true,"claim_progress":false,"max_claim":0,"max_draw":0,"max_sweep":0,"free_draw":true,"sweep":true,"unknown":[],"hidden":false});let options=Options::parse_for_route(Some(&saved),Route::Ruins).unwrap();assert_eq!(options.saved(),&saved);assert!(options.claim);assert!(!options.progress);assert_eq!((options.max_claim,options.max_draw,options.max_sweep),(0,0,0));assert!(!options.writes());let default=Options::parse_for_route(None,Route::Ruins).unwrap();assert_eq!((default.max_claim,default.max_draw,default.max_sweep),(144,2,3));assert!(default.claim&&default.progress&&default.draw);assert!(!default.sweep);}
#[test]fn ruins_exact_boolean_validation_includes_inactive_alias_and_never_uses_daily_overlay(){for row in [json!({"claim":1}),json!({"claim_award":0}),json!({"claim_progress":"false"}),json!({"buy_count":true}),json!({"do_challenge":true}),json!({"max_claim":true}),json!([])]{assert!(Options::parse_for_route(Some(&row),Route::Ruins).is_err());}let row=json!({"dry_run":true,"do_challenge":true,"buy_count":true});assert!(Options::parse_for_route(Some(&row),Route::Ruins).unwrap().dry);let daily=Options::complete_daily(&json!({})).unwrap();assert!(Options::replay_for_route(daily.saved(),daily.derived(),Route::Ruins).is_err());}
#[test]fn ruins_new_route_does_not_change_normal_heaven_options_or_old_serialized_field_shape(){let original=json!({"claim":false,"claim_award":true,"max_claim":0,"max_draw":0,"max_sweep":0});let heaven=Options::parse(Some(&original)).unwrap();let json=serde_json::to_value(&heaven).unwrap();assert!(json.get("route").is_none());let loaded:Options=serde_json::from_value(json).unwrap();assert_eq!(loaded,heaven);assert_eq!(loaded.route(),Route::Heaven);let ruins=Options::parse_for_route(Some(&original),Route::Ruins).unwrap();assert_eq!(serde_json::to_value(&ruins).unwrap()["route"],"ruins");assert_eq!(ruins.saved(),heaven.saved());}

#[test]
fn combination_push_item_projects_all_four_exact_schemas_and_preserves_equipment_metadata(){
    let codec=Codec::bundled().unwrap();
    for(storage,command)in[(1,10500u16),(3,10501),(4,10502),(5,10503)]{
        let mut row=combination_defaults(&codec.schema.recv["10510"].iter().find(|f|f.name=="item_list").unwrap().fields);
        row["storage"]=json!(storage);row["id"]=json!(7);row["base_id"]=json!(10030);row["quantity"]=json!(1);
        if storage==3{row["gemstones"]=json!([{"lev":4}]);row["holy_eqm_attr"]=json!([{"pos":1,"attr_id":6,"attr_val":88}]);}
        let projected=pushed_item(codec,command,&row).unwrap();assert!(projected.get("storage").is_none());
        let names=codec.schema.recv[&command.to_string()].iter().find(|f|f.name=="item_list").unwrap().fields.iter().map(|f|f.name.as_str()).collect::<BTreeSet<_>>();
        assert_eq!(projected.as_object().unwrap().keys().map(String::as_str).collect::<BTreeSet<_>>(),names);
        if storage==3{assert_eq!(projected["gemstones"],row["gemstones"]);assert_eq!(projected["holy_eqm_attr"],row["holy_eqm_attr"]);}
        let mut nonempty=row.clone();nonempty["gemstones"]=json!([{"lev":1}]);if storage!=3{assert!(pushed_item(codec,command,&nonempty).is_err());}
    }
}
#[test]
fn combination_complete_bag_credit_refuses_metadata_change_and_transient_debit(){
    let item=json!({"id":7,"base_id":10030,"quantity":2,"gemstones":[{"lev":2}],"holy_eqm_attr":[{"pos":1,"attr_id":6,"attr_val":88}]});
    let old=Bag{volume:100,open_times:0,items:BTreeMap::from([(7,item)])};let mut next=old.clone();next.items.get_mut(&7).unwrap()["quantity"]=json!(3);
    let mut seen=Vec::new();credit_bag(&old,&next,|bid,qty|{seen.push((bid,qty));Ok(())}).unwrap();assert_eq!(seen,vec![(10030,1)]);
    let mut changed=next.clone();changed.items.get_mut(&7).unwrap()["gemstones"]=json!([{"lev":3}]);assert!(credit_bag(&old,&changed,|_,_|Ok(())).is_err());
    let mut debited=old.clone();debited.items.get_mut(&7).unwrap()["quantity"]=json!(1);assert!(credit_bag(&old,&debited,|_,_|Ok(())).is_err());
    debited.items.clear();assert!(credit_bag(&old,&debited,|_,_|Ok(())).is_err());
}

fn combination_defaults(fields:&[crate::codec::Field])->Value{
    let mut row=serde_json::Map::new();for f in fields{row.insert(f.name.clone(),if f.kind=="array"{json!([])}else if f.kind=="string"{json!("")}else{json!(0)});}Value::Object(row)
}
