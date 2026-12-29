use super::*;
fn base()->Base{Base::parse(json!({"pass_id":80,"pass_num":0,"id":80,"room":25,"is_kill_boss":0,"map_id":1,"is_all_finish":0,"start_time":1793620000u32,"end_time":1793792800u32,"current_id":80})).unwrap()}
fn team()->Team{let hero=json!({"partner_id":7,"bid":1001,"hp":100,"now_hp":100,"power":1000});Team::parse(json!({"id":7,"combat_num":0,"partners":[hero]})).unwrap()}
fn chests()->Chests{Chests::parse(json!({"kill_mon":0,"list":(1..=5).map(|id|json!({"id":id,"status":0})).collect::<Vec<_>>()})).unwrap()}
fn room(id:u8,status:u8,event:u32)->Room{Room::parse(json!({"id":id,"status":status,"evt_id":event,"lock":0})).unwrap()}
fn rooms(values:Vec<Room>)->RoomList{RoomList::parse(json!({"room_list":values.iter().map(|room|room.raw.clone()).collect::<Vec<_>>()}),false).unwrap()}
fn event(kind:u32)->u32{Rules::bundled().unwrap().0["events"].as_object().unwrap().values().find(|row|row["type"]==kind).unwrap()["id"].as_u64().unwrap() as u32}
#[test]
fn labyrinth_registered_defaults_preserve_false_zero_null_empty_and_unknown_without_hidden_legacy_spend(){
    for raw in[Value::Null,json!(false),json!(0),json!(""),json!([]),json!({})]{let parsed=Options::parse(Some(&raw)).unwrap();assert_eq!(parsed.saved(),&raw);assert!(parsed.advance&&parsed.claim&&parsed.chests&&parsed.answer&&!parsed.dry);assert_eq!((parsed.bet,parsed.fist,parsed.max_rooms),(4,1,3000));}
    let raw=json!({"advance":false,"claim_box":false,"open_chests":false,"answer_try":false,"mora_bet":0,"mora_fist":3,"max_rooms":17,"dry_run":false,"use_kill":true,"kill_times":0,"shop_buy":"1","unknown":{"false":false,"zero":0,"null":null}});let parsed=Options::parse(Some(&raw)).unwrap();assert_eq!(parsed.saved(),&raw);assert!(!parsed.advance&&!parsed.claim&&!parsed.chests&&!parsed.answer);assert_eq!((parsed.bet,parsed.fist,parsed.max_rooms),(0,3,17));
}
#[test]
fn labyrinth_zero_room_boundary_precedes_event_switches_but_invalid_dry_or_room_limit_refuses(){
    let raw=json!({"max_rooms":0,"advance":null,"mora_bet":"unparsed","dry_run":false});assert!(!Options::parse(Some(&raw)).unwrap().writes());
    for raw in[json!({"max_rooms":0,"dry_run":0}),json!({"max_rooms":5001}),json!({"max_rooms":-1}),json!({"max_rooms":true}),json!({"mora_bet":5}),json!({"mora_fist":0}),json!({"answer_try":1}),json!([1])]{assert!(Options::parse(Some(&raw)).is_err(),"{raw}");}
}
#[test]
fn labyrinth_original_base_requires_all_ten_fields_and_does_not_guess_omitted_cycle_times(){
    let original=base();for key in["pass_id","pass_num","id","room","is_kill_boss","map_id","is_all_finish","start_time","end_time","current_id"]{let mut raw=original.raw.clone();raw.as_object_mut().unwrap().remove(key);assert!(Base::parse(raw).is_err());}
    let mut zero=original.raw;zero["start_time"]=json!(0);zero["end_time"]=json!(0);let value=Base::parse(zero).unwrap();assert!(value.open(1793621877));assert!(value.consumption_current(1793621877));
    let mut unknown=value.raw;unknown["start_time"]=json!(1793620000u32);let value=Base::parse(unknown).unwrap();assert!(value.open(1793621877));assert!(!value.consumption_current(1793621877));
}
#[test]
fn labyrinth_cycle_floor_and_original_consumption_sixty_second_cutoff_are_distinct(){
    let original=base();assert!(original.consumption_current(i64::from(original.end)-61));assert!(!original.consumption_current(i64::from(original.end)-60));assert!(original.open(i64::from(original.end)-1));assert!(!original.open(i64::from(original.end)));
    let mut raw=original.raw.clone();raw["end_time"]=json!(original.end+1);let foreign=Base::parse(raw).unwrap();assert!(original.same_cycle(&foreign,1793621877).is_err());
    let mut raw=original.raw.clone();raw["id"]=json!(81);raw["pass_num"]=json!(0);let next=Base::parse(raw).unwrap();assert!(original.same_cycle(&next,1793621877).is_ok());assert!(original.same_floor(&next,1793621877).is_err());
}
#[test]
fn labyrinth_partner_selection_uses_unique_nonresonant_species_sorted_by_star_power_level_and_id(){
    let hero=|id,bid,star,power,end|json!({"partner_id":id,"bid":bid,"star":star,"power":power,"lev":160,"end_time":end});let roster=json!({"partners":[hero(1,1001,8,1,0),hero(2,1001,9,2,0),hero(3,1002,10,999,7),hero(4,1003,8,2,0)]});assert_eq!(selection(&roster).unwrap(),json!({"plist":[{"id":2},{"id":4}]}));
    let mut duplicate=roster;duplicate["partners"][3]["partner_id"]=json!(1);assert!(selection(&duplicate).is_err());
}
#[test]
fn labyrinth_existing_roster_allows_native_overheal_and_switches_only_when_selected_member_dead(){
    let mut raw=team().raw;raw["partners"][0]["now_hp"]=json!(150);let current=Team::parse(raw.clone()).unwrap();assert_eq!(current.fighter().unwrap(),Some(7));raw["partners"][0]["now_hp"]=json!(0);let mut second=raw["partners"][0].clone();second["partner_id"]=json!(8);second["bid"]=json!(1002);second["now_hp"]=json!(1);raw["partners"].as_array_mut().unwrap().push(second);assert_eq!(Team::parse(raw).unwrap().fighter().unwrap(),Some(8));
}
#[test]
fn labyrinth_original_guess_highest_diamond_tier_and_explicit_zero_are_not_coerced(){
    let rules=Rules::bundled().unwrap();let id=event(3);let original=Options::parse(None).unwrap();let(ext,cost)=rules.event_cost(id,&original).unwrap();assert_eq!(ext,json!([{"type":1,"val":1},{"type":2,"val":4}]).as_array().unwrap().clone());assert_eq!(cost,BTreeMap::from([(3,200)]));
    let zero=Options::parse(Some(&json!({"mora_bet":0}))).unwrap();assert!(rules.event_cost(id,&zero).is_err());for(bet,bid,amount)in[(1,1,50000),(2,1,200000),(3,3,50)]{let options=Options::parse(Some(&json!({"mora_bet":bet}))).unwrap();assert_eq!(rules.event_cost(id,&options).unwrap().1,BTreeMap::from([(bid,amount)]));}
}
#[test]
fn labyrinth_item_chest_uses_original_owned_key_cost_and_closed_option_never_plans_consumption(){
    let rules=Rules::bundled().unwrap();let id=event(4);let options=Options::parse(None).unwrap();let(_,cost)=rules.event_cost(id,&options).unwrap();assert_eq!(cost,BTreeMap::from([(10152,1)]));let disabled=Options::parse(Some(&json!({"open_chests":false,"claim_box":false}))).unwrap();let selected=choose(&base(),&rooms(vec![room(1,2,id)]),&team(),&chests(),&json!({}),&disabled,&Progress::initial(),None).unwrap();assert!(matches!(selected,Selection::Deferred(1,_)));
}
#[test]
fn labyrinth_portal_is_deferred_until_every_original_nonportal_room_has_been_considered(){
    let list=rooms(vec![room(1,3,99999),room(2,2,event(10))]);let options=Options::parse(None).unwrap();let selected=choose(&base(),&list,&team(),&chests(),&json!({}),&options,&Progress::initial(),None).unwrap();assert!(matches!(selected,Selection::Action(plan)if plan.room==2&&plan.phase==Phase::FreeEvent));let mut progress=Progress::initial();progress.defer(&base(),list.find(2).unwrap(),"猜拳已关闭").unwrap();assert!(progress.blocked_portal(&base(), &list, &options));
}
#[test]
fn labyrinth_finished_floor_keeps_old_chest_progress_and_requires_empty_reset_to_select_team() {
    let mut raw = base().raw;
    raw["is_all_finish"] = json!(1);
    let completed = Base::parse(raw.clone()).unwrap();
    assert!(completed.next_floor().unwrap());
    let empty_team = Team::parse(json!({"id":0,"combat_num":0,"partners":[]})).unwrap();
    let empty_rooms = RoomList::parse(json!({"room_list":[]}), true).unwrap();
    let roster = json!({"partners":[{"partner_id":7,"bid":1001,"star":8,"lev":160,"power":1000,"end_time":0}]});
    let options = Options::parse(None).unwrap();
    let progress = Progress::initial();
    let plan = choose(&completed, &empty_rooms, &empty_team, &chests(), &roster, &options, &progress, None).unwrap();
    assert!(matches!(plan, Selection::Action(plan) if plan.phase == Phase::SelectTeam));

    let mut original_chests = chests().raw;
    original_chests["kill_mon"] = json!(5);
    original_chests["list"][0]["status"] = json!(1);
    let pending = Chests::parse(original_chests).unwrap();
    assert!(choose(&completed, &empty_rooms, &empty_team, &pending, &roster, &options, &progress, None).is_err());
    assert!(choose(&base(), &empty_rooms, &empty_team, &pending, &roster, &options, &progress, None).is_err());

    let portal = rooms(vec![room(1, 3, 99999)]);
    let plan = choose(&completed, &portal, &team(), &pending, &roster, &options, &progress, None).unwrap();
    assert!(matches!(plan, Selection::Action(plan) if plan.phase == Phase::Portal));

    raw["id"] = json!(100);
    raw["current_id"] = json!(100);
    let terminal = Base::parse(raw).unwrap();
    assert!(!terminal.next_floor().unwrap());
    let plan = choose(&terminal, &empty_rooms, &empty_team, &pending, &roster, &options, &progress, None).unwrap();
    assert!(matches!(plan, Selection::Action(plan) if plan.phase == Phase::RoundChest && plan.body["id"] == 1));
}
#[test]
fn labyrinth_boss_same_room_may_become_portal_only_with_original_boss_flag_transition(){
    let old=room(1,2,event(2));let next=room(1,3,99999);let before=base();let mut raw=before.raw.clone();raw["is_kill_boss"]=json!(1);let after=Base::parse(raw).unwrap();assert!(old.completed(&next,&before,&after).is_ok());assert!(old.completed(&next,&before,&before).is_err());
}
#[test]
fn labyrinth_chest_all_five_thresholds_and_single_claim_transition_are_independently_required(){
    let mut raw=chests().raw;raw["kill_mon"]=json!(5);raw["list"][0]["status"]=json!(1);let before=Chests::parse(raw.clone()).unwrap();assert_eq!(before.next(),Some(1));raw["list"][0]["status"]=json!(2);let after=Chests::parse(raw.clone()).unwrap();before.claimed(&after,1).unwrap();raw["kill_mon"]=json!(4);raw["list"][0]["status"]=json!(1);assert!(Chests::parse(raw).is_err());
}
#[test]
fn labyrinth_shop_catalog_rejects_ambiguous_currency_duplicate_or_unrepresentable_buy_id(){
    let row=json!({"id":1,"pay_type":3,"pay_val":100,"bid":72001,"num":10,"is_buy":0,"discount":5});let shop=Shop::parse(json!({"list":[row.clone()]})).unwrap();let plan=Plan::merchant(&base(),&shop,1,&Progress::initial()).unwrap();assert_eq!(plan.category(),"merchant");assert_eq!(plan.costs_diamonds(),100);assert_eq!(plan.awards,BTreeMap::from([(72001,10)]));
    assert!(Shop::parse(json!({"list":[row.clone(),row.clone()]})).is_err());let mut bad=row.clone();bad["pay_type"]=json!(15);assert!(Shop::parse(json!({"list":[bad]})).is_err());let mut too_big=row;too_big["id"]=json!(256);assert!(Shop::parse(json!({"list":[too_big]})).unwrap().target(256).is_err());
}
#[test]
fn labyrinth_question_configuration_contains_choices_without_fabricated_correct_answer_key(){
    let rules=Rules::bundled().unwrap();for(id,row)in rules.0["questions"].as_object().unwrap(){assert!(row.get("answer").is_none());assert!(row.get("right").is_none());let choice=rules.answer_choice(id.parse().unwrap()).unwrap();assert!((1..=4).contains(&choice));assert!(row[["a","b","c","d"][choice as usize-1]].as_str().is_some_and(|value|!value.is_empty()));}
}

fn resource_snapshot()->Snapshot{
    let codec=crate::codec::Codec::bundled().unwrap();let mut assets=codec.schema.recv["10302"].iter().map(|field|(field.name.clone(),json!(0))).collect::<serde_json::Map<_,_>>();
    assets.insert("lev".into(),json!(120));assets.insert("gold".into(),json!(10000));assets.insert("coin".into(),json!(50000));
    Snapshot{base:base(),rooms:rooms(vec![room(1,2,event(1))]),team:team(),chests:chests(),shop:Shop::parse(json!({"list":[]})).unwrap(),
        buffs:json!({"buff_list":[],"holiday_buff_list":[]}),skills:json!({"skill_list":[]}),idle:json!({"is_in_combat":0}),role:json!({"rid":7,"srv_id":"ns_300","name":"Fixture"}),
        assets:Value::Object(assets),bags:[10500,10501,10502,10503].into_iter().map(|command|(command,Bag{volume:100,open_times:0,items:BTreeMap::new()})).collect(),roster:json!({"partners":[]}),time:1793621877,cursor:1}
}
#[test]
fn labyrinth_guess_selection_respects_wager_boss_and_final_floor() {
    let mut snap = resource_snapshot();
    snap.rooms = rooms(vec![room(1, 3, 99999), room(2, 2, event(3))]);
    let enabled = Options::parse(None).unwrap();
    let disabled = Options::parse(Some(&json!({"mora_bet":0}))).unwrap();
    let mut progress = Progress::initial();
    assert!(matches!(snap.plan(&enabled, &progress, None).unwrap(),
        Selection::Action(p) if p.phase == Phase::Guess && p.costs_diamonds() == 200));
    let Selection::Deferred(id, reason) = snap.plan(&disabled, &progress, None).unwrap() else { panic!() };
    progress.defer(&snap.base, snap.rooms.find(id).unwrap(), &reason).unwrap();
    assert!(matches!(snap.plan(&disabled, &progress, None).unwrap(), Selection::Finished));
    snap.base.boss = true;
    assert!(progress.blocked_portal(&snap.base, &snap.rooms, &enabled));
    let Selection::Action(door) = snap.plan(&disabled, &progress, None).unwrap() else { panic!() };
    assert_eq!(door.phase, Phase::Portal);
    let next = progress.advance(&door, &uuid::Uuid::new_v4().simple().to_string(), false, false, false).unwrap();
    assert!(next.deferred.is_empty());
    snap.base.all = true;
    assert!(snap.incomplete_reason(&progress, &disabled).unwrap().is_some());
    snap.base.floor = 100;
    snap.base.all = false;
    snap.rooms = rooms(vec![room(1, 3, 99999)]);
    assert!(snap.incomplete_reason(&next, &disabled).unwrap().is_some());
    snap.base.all = true;
    assert_eq!(snap.incomplete_reason(&next, &disabled).unwrap(), None);
}

#[test]
fn labyrinth_shortages_do_not_mask_missing_balance_or_claim_completion() {
    let mut snap = resource_snapshot();
    snap.base.boss = true;
    snap.rooms = rooms(vec![room(1, 3, 99999), room(2, 2, event(3)), room(3, 2, event(4))]);
    let enabled = Options::parse(None).unwrap();
    let disabled = Options::parse(Some(&json!({"mora_bet":0}))).unwrap();
    let mut progress = Progress::initial();
    snap.assets["gold"] = json!(199);
    assert!(matches!(snap.plan(&enabled, &progress, None).unwrap(),
        Selection::Deferred(2, reason) if reason.contains("需要200钻石，当前199")));
    snap.assets["gold"] = Value::Null;
    assert!(snap.plan(&enabled, &progress, None).is_err());
    for expected in [2, 3] {
        let Selection::Deferred(id, reason) = snap.plan(&disabled, &progress, None).unwrap() else { panic!() };
        assert_eq!(id, expected);
        progress.defer(&snap.base, snap.rooms.find(id).unwrap(), &reason).unwrap();
    }
    assert_eq!(snap.incomplete_reason(&progress, &disabled).unwrap().unwrap(), "第80层第3房：秘寶鑰匙不足，未补购");
    let Selection::Action(door) = snap.plan(&disabled, &progress, None).unwrap() else { panic!() };
    assert_eq!(door.phase, Phase::Portal);
    let next = progress.advance(&door, &uuid::Uuid::new_v4().simple().to_string(), false, false, false).unwrap();
    assert_eq!(next.deferred.len(), 1);
    assert!(next.deferred.contains_key("80:3"));
}

fn resource_packet(command:u16,sequence:u64,value:Value)->crate::transport::Packet{
    let codec=crate::codec::Codec::bundled().unwrap();let body=crate::codec::encode_fields(&codec.schema.recv[&command.to_string()],&value,0).unwrap();let parsed=codec.decode(command,&body).unwrap();assert!(parsed.tail.is_empty());assert_eq!(parsed.data,value);
    crate::transport::Packet{command,sequence,body:body.into(),data:Some(value),tail:Vec::new().into()}
}
#[test]
fn labyrinth_complete_unchanged_wallet_does_not_invent_baselines_for_dictionary_only_assets(){
    let before=resource_snapshot();let mut after=before.clone();after.time+=1;after.cursor=2;
    let history=vec![resource_packet(10302,2,after.assets.clone())];
    let facts=super::resources::resources(crate::codec::Codec::bundled().unwrap(),&before,&after,&history,&BTreeMap::new(),&BTreeMap::new()).unwrap();
    assert_eq!(facts["observedDebits"],json!({}));assert_eq!(facts["observedCredits"],json!({}));
    for bid in[6,12,15,16,19,26,33,37]{assert!(before.money(bid).is_err(),"dictionary label {bid} has no native full baseline");}
}
#[test]
fn labyrinth_unobserved_requested_cost_reward_or_push_still_refuses_confirmation(){
    let before=resource_snapshot();let after=before.clone();let codec=crate::codec::Codec::bundled().unwrap();
    for bid in[6,12,15,16,19,26,33,37]{let request=BTreeMap::from([(bid,1)]);
        assert!(super::resources::resources(codec,&before,&after,&[],&request,&BTreeMap::new()).is_err());
        assert!(super::resources::resources(codec,&before,&after,&[],&BTreeMap::new(),&request).is_err());
    }
    let history=vec![resource_packet(10305,2,json!({"assets":[{"label":6,"val":0}]}))];
    assert!(super::resources::resources(codec,&before,&after,&history,&BTreeMap::new(),&BTreeMap::new()).is_err());
}
#[test]
fn labyrinth_observed_wallet_keeps_exact_guess_gross_debit_income_and_refuses_debit_refund(){
    let before=resource_snapshot();let codec=crate::codec::Codec::bundled().unwrap();let mut after=before.clone();after.assets["gold"]=json!(10020);
    let history=vec![resource_packet(10305,2,json!({"assets":[{"label":3,"val":9800}]})),resource_packet(10305,3,json!({"assets":[{"label":3,"val":10020}]})),resource_packet(10302,4,after.assets.clone())];
    let facts=super::resources::resources(codec,&before,&after,&history,&BTreeMap::from([(3,200)]),&BTreeMap::from([(3,220)])).unwrap();
    assert_eq!(facts["diamondSpent"],200);assert_eq!(facts["diamondIncome"],220);assert_eq!(facts["observedDebits"]["3"],200);assert_eq!(facts["observedCredits"]["3"],220);
    let refund=vec![resource_packet(10305,2,json!({"assets":[{"label":3,"val":9999}]})),resource_packet(10305,3,json!({"assets":[{"label":3,"val":10000}]}))];
    assert!(super::resources::resources(codec,&before,&before,&refund,&BTreeMap::new(),&BTreeMap::new()).is_err());
}

#[test]
fn labyrinth_optional_shop_never_preempts_guess_or_portal_and_old_receipts_still_replay() {
    let mut raw = base().raw;
    raw["is_kill_boss"] = json!(1);
    let floor=Base::parse(raw).unwrap();
    let list=rooms(vec![room(16,2,event(14)),room(20,2,event(3)),room(25,3,99999)]);
    let options=Options::parse(None).unwrap();
    let choose_at=|progress:&Progress, list:&RoomList|choose(&floor,list,&team(),&chests(),&json!({}),&options,progress,None).unwrap();
    let progress=Progress::initial();
    assert!(matches!(choose_at(&progress,&list),Selection::Action(p) if p.phase==Phase::Guess && p.room==20));
    let finished=rooms(vec![room(16,2,event(14)),room(20,3,event(3)),room(25,3,99999)]);
    assert!(matches!(choose_at(&progress,&finished),Selection::Action(p) if p.phase==Phase::Portal));
    let mut old=serde_json::to_value(&progress).unwrap();old.as_object_mut().unwrap().remove("skip_shop");
    let legacy:Progress=serde_json::from_value(old.clone()).unwrap();
    assert_eq!(serde_json::to_value(&legacy).unwrap(),old);
    assert!(matches!(choose_at(&legacy,&list),Selection::Action(p) if p.phase==Phase::ShopBrowse && p.room==16));
}
