use super::*;
#[tokio::test]
async fn interstellar_round_before_positive_preparation_ack_stops_before_round_control(){
    rejected_preparation(Fault::EarlyRound).await;
}
#[tokio::test]
async fn interstellar_skill_before_positive_preparation_ack_stops_before_skill_control(){
    rejected_preparation(Fault::EarlySkill).await;
}
#[tokio::test]
async fn interstellar_settlement_without_preparation_ack_remains_unknown(){
    rejected_preparation(Fault::MissingPrepareAck).await;
}
#[tokio::test]
async fn interstellar_explicit_preparation_rejection_never_sends_a_later_control(){
    rejected_preparation(Fault::RejectPrepareAck).await;
}
#[tokio::test]
async fn interstellar_duplicate_preparation_ack_stops_without_round_or_skill_control(){
    rejected_preparation(Fault::DuplicatePrepareAck).await;
}
async fn rejected_preparation(fault:Fault){
    let mut saved=options();saved["skip_fight"]=json!(false);
    let run=execute(fixture(saved,7,None,NOW).await,World::new(7),fault).await;
    assert_eq!(result(&run).kind,Kind::Pending,"{fault:?}");assert_eq!(result(&run).done,0);
    assert_eq!(run.trace.controls,vec![20028]);assert_eq!(run.trace.writes.len(),1);
    let records=parsed(&run);assert_eq!(records.len(),1);assert_eq!(records[0]["state"],"ack");assert!(records[0]["known"].is_null());
    assert_eq!(records[0]["controls"].as_array().unwrap().len(),1);assert_eq!(records[0]["controls"][0]["written"],true);
}
#[tokio::test]
async fn interstellar_two_skill_announcements_after_same_round_both_receive_original_control(){
    let mut saved=options();saved["skip_fight"]=json!(false);
    let run=execute(fixture(saved,7,None,NOW).await,World::new(7),Fault::MultipleSkills).await;
    assert_eq!(result(&run).kind,Kind::Completed);assert_eq!(result(&run).done,1);
    assert_eq!(run.trace.controls,vec![20028,20019,20005,20005]);
    assert!(parsed(&run).iter().all(|record|record["state"]=="complete"));
}
#[tokio::test]
async fn interstellar_owned_resume_repeats_preparation_then_continues_same_accepted_battle(){
    let mut saved=options();saved["skip_fight"]=json!(false);
    let run=execute(fixture(saved,7,None,NOW).await,World::new(7),Fault::ResumeBattle).await;
    assert_eq!(result(&run).kind,Kind::Completed);assert_eq!(result(&run).done,1);
    assert_eq!(run.trace.controls,vec![20028,20019,20005,20028,20019,20005]);
    let records=parsed(&run);assert_eq!(records[0]["state"],"complete");assert_eq!(records[0]["controls"].as_array().unwrap().len(),6);
}
#[tokio::test]
async fn interstellar_live_partial_saved_team_is_filled_and_reloaded_before_first_fight(){
    let mut world=World::new(7);world.team["pos_info"]=json!([{"pos":2,"id":1,"flag":0}]);
    let run=execute(fixture(options(),7,None,NOW).await,world,Fault::None).await;
    assert_eq!(result(&run).kind,Kind::Completed);assert_eq!(result(&run).done,1);
    assert_eq!(run.trace.writes[0].0,28611);assert_eq!(run.trace.writes[0].1["hallows_id"],77);
    assert_eq!(run.trace.writes[0].1["pos_info"],json!([{"pos":1,"id":2,"flag":0},{"pos":2,"id":1,"flag":0}]));
    assert_eq!(parsed(&run)[0]["state"],"complete");assert_eq!(parsed(&run)[1]["before"]["snapshot"]["team"]["raw"],run.trace.writes[0].1);
}
#[tokio::test]
async fn interstellar_settled_loss_allows_only_deployed_survivor_hp_to_increase(){
    let mut saved=options();saved["max_rounds"]=json!(1);let mut world=World::new(7);world.heroes[0]["hp_per"]=json!(50);
    let run=execute(fixture(saved,7,None,NOW).await,world,Fault::HealLoss).await;
    assert_eq!(result(&run).done,1);assert_eq!(run.trace.writes.len(),1);
    assert_eq!(result(&run).evidence[0]["losses"],1);let records=parsed(&run);assert_eq!(records[0]["state"],"complete");
    assert_eq!(records[0]["known"]["facts"]["after"]["heroes"][0]["hp_per"],70);assert_eq!(records[0]["known"]["facts"]["awards"],json!({}));
}

#[tokio::test]
async fn interstellar_desktop_projection_preserves_hidden_playback_option_without_granting_a_new_skip_command(){
    let mut saved=options();saved["skip_fight"]=json!(false);saved["skip_playback"]=json!(true);
    let run=execute(fixture(saved,7,None,NOW).await,World::new(7),Fault::None).await;
    assert_eq!(result(&run).kind,Kind::Completed);assert_eq!(run.trace.controls,vec![20028,20019,20005]);
    assert!(!run.trace.commands.contains(&20062));assert_eq!(parsed(&run)[0]["before"]["options"]["skip_playback"],true);
}
#[tokio::test]
async fn interstellar_durable_replay_rejects_a_round_moved_before_its_preparation_ack(){
    let mut saved=options();saved["skip_fight"]=json!(false);
    let run=execute(fixture(saved,7,None,NOW).await,World::new(7),Fault::None).await;
    let record=&parsed(&run)[0];let codec=Codec::bundled().unwrap();
    let before:crate::interstellar::Snapshot=serde_json::from_value(record["before"]["snapshot"].clone()).unwrap();
    let plan:crate::interstellar::Plan=serde_json::from_value(record["before"]["plan"].clone()).unwrap();
    let history=record["known"]["history"].as_array().unwrap();
    let packet=|row:&Value|Packet{sequence:row["sequence"].as_u64().unwrap(),command:row["command"].as_u64().unwrap() as u16,
        body:serde_json::from_value::<Vec<u8>>(row["body"].clone()).unwrap().into(),data:Some(row["data"].clone()),tail:Vec::new().into()};
    let mut history=history.iter().map(packet).collect::<Vec<_>>();let ack=packet(&record["ack"]);
    let packets=record["known"]["after"].as_array().unwrap().iter().map(packet).collect::<Vec<_>>();
    let reads:Vec<crate::interstellar::Read>=serde_json::from_value(record["known"]["reads"].clone()).unwrap();
    let(after,_)=crate::interstellar::native_snapshot(&codec,&crate::login::gateway::Role{rid:7,server_id:"ns_300".into(),name:"Fixture".into(),level:160},&packets,&reads).unwrap();
    let mut controls:Vec<crate::interstellar::Control>=serde_json::from_value(record["known"]["controls"].clone()).unwrap();
    assert!(crate::interstellar::delivered(&codec,&before,&after,&plan,&ack,&history,&controls).is_ok());
    let prepare=history.iter().position(|row|row.command==20028).unwrap();let round=history.iter().position(|row|row.command==20002).unwrap();
    let prepare_sequence=history[prepare].sequence;let round_sequence=history[round].sequence;
    history.swap(prepare,round);history[prepare].sequence=prepare_sequence;history[round].sequence=round_sequence;
    for control in &mut controls{if control.trigger==round_sequence{control.trigger=prepare_sequence;}}
    assert!(crate::interstellar::delivered(&codec,&before,&after,&plan,&ack,&history,&controls).is_err());
}
