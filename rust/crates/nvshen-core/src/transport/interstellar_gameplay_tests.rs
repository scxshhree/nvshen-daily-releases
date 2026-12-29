use super::*;
#[tokio::test]
async fn interstellar_saved_zero_floors_skips_before_unparsed_other_switches_and_preserves_original_files(){
    let f=fixture(json!({"floors":0,"max_rounds":"unread","do_fight":null,"unknown":{"zero":0,"false":false,"null":null}}),7,None,NOW).await;
    let original=fs::read(f.source.join("task_params.json")).unwrap();let protected=fs::read(f.root.path().join("settings.protected")).unwrap();let accounts=fs::read(&f.accounts).unwrap();
    let run=execute(f,World::new(7),Fault::None).await;no_mutation(&run);assert_eq!(result(&run).kind,Kind::Skipped);assert!(run.trace.commands.is_empty());
    assert_eq!(fs::read(run.source.join("task_params.json")).unwrap(),original);assert_eq!(fs::read(run.root.path().join("settings.protected")).unwrap(),protected);assert_eq!(fs::read(&run.accounts).unwrap(),accounts);
}
#[tokio::test]
async fn interstellar_saved_dry_run_reads_only_current_cycle_and_map_without_reservation_or_gameplay(){
    let mut saved=options();saved["dry_run"]=json!(true);let f=fixture(saved,7,None,NOW).await;let original=fs::read(f.source.join("task_params.json")).unwrap();let protected=fs::read(f.root.path().join("settings.protected")).unwrap();
    let run=execute(f,World::new(7),Fault::None).await;no_mutation(&run);assert_eq!(result(&run).kind,Kind::Skipped);assert!(run.trace.commands.contains(&28603));assert!(run.trace.commands.contains(&28602));
    assert!(run.trace.commands.iter().all(|command|[10300,1199,28602,28603].contains(command)));assert_eq!(fs::read(run.source.join("task_params.json")).unwrap(),original);assert_eq!(fs::read(run.root.path().join("settings.protected")).unwrap(),protected);
}
#[tokio::test]
async fn interstellar_full_enter_fallback_team_fight_relic_and_chest_have_independent_native_settlement(){
    let mut world=World::new(7);world.closed();world.team=native(28612,json!({"formation_type":0,"hallows_id":77,"pos_info":[]}));
    let run=execute(fixture(options(),7,None,NOW).await,world,Fault::None).await;assert_eq!(result(&run).kind,Kind::Completed);assert_eq!(result(&run).done,1);
    assert_eq!(run.trace.writes.iter().map(|row|row.0).collect::<Vec<_>>(),vec![28601,28611,28600,28600,28600,28605]);assert!(run.trace.controls.is_empty());
    let records=parsed(&run);assert_eq!(records.len(),6);assert!(records.iter().all(|row|row["state"]=="complete"));assert_eq!(records[1]["before"]["plan"]["body"]["hallows_id"],77);
    assert_eq!(records[2]["known"]["facts"]["awards"]["1"],82400);assert_eq!(records[4]["known"]["facts"]["after"]["buffs"]["buffs"],json!([{"buff_id":10102}]));assert_eq!(records[5]["known"]["facts"]["awards"]["3"],5);
    assert!(records.iter().skip(1).all(|row|row["before"]["run"]==records[0]["before"]["run"]));assert!(records.iter().enumerate().all(|(index,row)|row["before"]["plan"]["progress"]["chain"].as_array().unwrap().len()==index));
    let db=Connection::open(run.source.join("diamond_spending.sqlite3")).unwrap();assert_eq!(db.query_row::<u32,_,_>("SELECT COUNT(*) FROM entries",[],|row|row.get(0)).unwrap(),0);
}
#[tokio::test]
async fn interstellar_three_native_floors_keep_all_confirmed_prefix_and_complete_only_final_chest(){
    let mut saved=options();saved["floors"]=json!(3);saved["max_rounds"]=json!(20);saved["next_floor"]=json!(true);let mut world=World::new(7);world.full_game=true;
    let run=execute(fixture(saved,7,None,NOW).await,world,Fault::None).await;assert_eq!(result(&run).kind,Kind::Completed);assert_eq!(result(&run).done,3);
    assert_eq!(run.trace.writes.iter().filter(|row|row.0==28604).map(|row|row.1.clone()).collect::<Vec<_>>(),vec![json!({"floor":2,"difficulty":1}),json!({"floor":3,"difficulty":1})]);
    let evidence=&result(&run).evidence[0];assert_eq!(evidence["allFinished"],true);assert_eq!(evidence["floors"],3);assert_eq!(evidence["chests"],3);assert_eq!(evidence["wins"],3);assert_eq!(evidence["losses"],0);
    assert!(parsed(&run).iter().all(|row|row["state"]=="complete"));assert!(!run.trace.commands.iter().any(|command|[10515,28610,28623,23100].contains(command)));
    // Native 28620 is a list of acquired relic occurrences. The same selected
    // relic on three floors remains three entries; delivered() still proves
    // exactly one selected occurrence was appended by each original attempt.
    let records=parsed(&run);let last=records.last().unwrap();let buffs=last["known"]["after"].as_array().unwrap().iter().find(|p|p["command"]==28620).unwrap()["data"]["buffs"].as_array().unwrap();
    assert_eq!(buffs, &vec![json!({"buff_id":10102});3]);

}
#[tokio::test]
async fn interstellar_saved_fight_false_never_advances_monster_or_claims_a_completion(){
    let mut saved=options();saved["do_fight"]=json!(false);let run=execute(fixture(saved,7,None,NOW).await,World::new(7),Fault::None).await;no_mutation(&run);
    assert_eq!(result(&run).kind,Kind::Ready);assert_eq!(result(&run).evidence[0]["allFinished"],false);assert_eq!(result(&run).evidence[0]["exhausted"],false);
}
#[tokio::test]
async fn interstellar_saved_box_false_and_next_false_keep_distinct_original_boundaries(){
    let mut saved=options();saved["claim_box"]=json!(false);let mut world=World::new(7);world.ready_box(1);let run=execute(fixture(saved,7,None,NOW).await,world,Fault::None).await;no_mutation(&run);assert!(!run.trace.commands.contains(&28605));
    let mut world=World::new(7);world.ready_box(1);let run=execute(fixture(options(),7,None,NOW).await,world,Fault::None).await;assert_eq!(run.trace.writes.iter().map(|row|row.0).collect::<Vec<_>>(),vec![28605]);assert!(!run.trace.commands.contains(&28604));assert_eq!(result(&run).evidence[0]["allFinished"],false);assert_eq!(parsed(&run)[0]["state"],"complete");
}
#[tokio::test]
async fn interstellar_real_saved_no_skip_drives_original_control_acks_and_exact_owned_formation(){
    let mut saved=options();saved["skip_fight"]=json!(false);let run=execute(fixture(saved,7,None,NOW).await,World::new(7),Fault::None).await;
    assert_eq!(result(&run).done,1);assert_eq!(result(&run).kind,Kind::Completed);assert_eq!(run.trace.controls,vec![20028,20019,20005]);assert!(!run.trace.writes[0].1["ext_list"].as_array().unwrap().iter().any(|row|row["type"]==10));
    let record=&parsed(&run)[0];assert_eq!(record["state"],"complete");assert_eq!(record["controls"].as_array().unwrap().len(),3);assert!(record["controls"].as_array().unwrap().iter().all(|row|row["written"]==true));
}
#[tokio::test]
async fn interstellar_actual_fight_type_prompt_is_signed_as_forty_before_preparation(){
    let mut saved=options();saved["skip_fight"]=json!(false);let run=execute(fixture(saved,7,None,NOW).await,World::new(7),Fault::Handshake).await;
    assert_eq!(result(&run).done,1);assert_eq!(run.trace.controls,vec![10958,20028,20019,20005]);let records=parsed(&run);assert_eq!(records[0]["controls"][0]["trigger"]["command"],10957);assert_eq!(records[0]["controls"][0]["control"]["command"],10958);
}
#[tokio::test]
async fn interstellar_genuine_loss_requires_hp_change_then_double_observation_of_all_fallen_and_never_retries(){
    let run=execute(fixture(options(),7,None,NOW).await,World::new(7),Fault::Loss).await;assert_eq!(result(&run).done,1);assert_eq!(run.trace.writes.len(),1);assert_eq!(result(&run).evidence[0]["losses"],1);assert_eq!(result(&run).evidence[0]["wins"],0);assert_eq!(result(&run).evidence[0]["exhausted"],true);assert_eq!(result(&run).evidence[0]["allFinished"],false);
    assert_eq!(parsed(&run)[0]["state"],"complete");assert_eq!(parsed(&run)[0]["known"]["facts"]["awards"],json!({}));assert!(!run.trace.commands.contains(&10515));
    assert_eq!(result(&run).evidence[0]["terminalObservation"]["kind"],"interstellar-native-all-fallen-double-v1");assert_eq!(result(&run).evidence[0]["terminalObservation"]["reads"].as_array().unwrap().len(),32);
}
#[tokio::test]
async fn interstellar_all_fallen_after_existing_floor_chest_is_confirmed_before_any_next_floor(){
    let mut saved=options();saved["floors"]=json!(3);saved["next_floor"]=json!(true);let mut world=World::new(7);world.ready_box(1);for hero in &mut world.heroes{hero["hp_per"]=json!(0);}
    let run=execute(fixture(saved,7,None,NOW).await,world,Fault::None).await;assert_eq!(run.trace.writes.iter().map(|row|row.0).collect::<Vec<_>>(),vec![28605]);assert_eq!(result(&run).evidence[0]["chests"],1);assert_eq!(result(&run).evidence[0]["exhausted"],true);assert_eq!(result(&run).evidence[0]["allFinished"],false);assert_eq!(parsed(&run)[0]["state"],"complete");
}
#[tokio::test]
async fn interstellar_free_spring_and_altar_require_real_independent_partner_health_changes(){
    for event in[710203,710204]{let mut world=World::new(7);world.floor(1,event);world.heroes[0]["hp_per"]=json!(if event==710204{0}else{10});
        let run=execute(fixture(options(),7,None,NOW).await,world,Fault::None).await;assert_eq!(run.trace.writes.iter().map(|row|row.0).collect::<Vec<_>>(),vec![28600,28605]);let records=parsed(&run);assert!(records.iter().all(|row|row["state"]=="complete"));assert_eq!(records[0]["known"]["facts"]["after"]["heroes"][0]["hp_per"],if event==710204{70}else{40});assert!(!run.trace.commands.contains(&10515));}
}
#[tokio::test]
async fn interstellar_free_hire_selects_only_current_offered_position_and_merchant_never_purchases(){
    for event in[710205,710206]{let mut world=World::new(7);world.floor(1,event);let run=execute(fixture(options(),7,None,NOW).await,world,Fault::None).await;assert!(parsed(&run).iter().all(|row|row["state"]=="complete"));
        let values=run.trace.writes.iter().filter(|row|row.0==28600).map(|row|row.1.clone()).collect::<Vec<_>>();if event==710205{assert_eq!(values.len(),2);assert_eq!(values[1]["ext_list"],json!([{"type":9,"val1":2,"val2":0}]));assert_eq!(parsed(&run)[1]["known"]["facts"]["after"]["heroes"].as_array().unwrap().len(),3);}
        else{assert_eq!(values.len(),4);assert_eq!(values.iter().map(|value|value["action"].clone()).collect::<Vec<_>>(),vec![json!(0),json!(1),json!(0),json!(1)]);assert_eq!(values[1]["ext_list"][0]["type"],6);assert_eq!(values[3]["ext_list"][0]["type"],8);}
        assert!(values.iter().all(|value|value["ext_list"].as_array().unwrap().iter().all(|row|row["type"]!=7)));assert!(!run.trace.commands.contains(&28623));}
}
#[tokio::test]
async fn interstellar_bulk_order_only_claims_existing_entitlement_with_item_and_paid_credit_no_purchase(){
    for paid in[false,true]{let mut saved=options();saved["do_fight"]=json!(false);saved["claim_order"]=json!(true);let mut world=World::new(7);world.order["lev"]=json!(1);world.order["rmb_status"]=json!(u8::from(paid));
        let run=execute(fixture(saved,7,None,NOW).await,world,Fault::None).await;assert_eq!(run.trace.writes,vec![(28617,json!({"id":0}))]);let records=parsed(&run);assert_eq!(records[0]["state"],"complete");assert_eq!(records[0]["known"]["facts"]["awards"]["10602"],2);if paid{assert_eq!(records[0]["known"]["facts"]["awards"]["3"],1000);assert_eq!(records[0]["known"]["facts"]["awards"]["10603"],2);}
        assert_eq!(result(&run).evidence[0]["orderRewards"],if paid{2}else{1});assert!(run.trace.commands.iter().all(|command|![28615,28618,28619,28623,10515].contains(command)));}
}
#[tokio::test]
async fn interstellar_long_real_fight_refreshes_native_time_without_renewing_original_selected_mutation(){
    let mut saved=options();saved["skip_fight"]=json!(false);let run=execute(fixture(saved,7,None,NOW).await,World::new(7),Fault::LongBattle).await;
    assert_eq!(result(&run).done,1);assert_eq!(result(&run).kind,Kind::Completed);assert!(run.trace.clocks>=5);assert_eq!(run.trace.writes.iter().filter(|row|row.1["ext_list"].as_array().is_some_and(|rows|rows.iter().any(|row|row["type"]==1))).count(),1);assert_eq!(parsed(&run)[0]["state"],"complete");
}
