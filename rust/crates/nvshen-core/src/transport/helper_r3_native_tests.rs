//! Full original saved service/Actor/native clock/TCP/SQL paths. Definitions
//! only: root owns compilation and execution; no model-only completion facts.
use super::*;
fn research_world(bid:u32,claim:bool)->HelperWorld {
    let mut world=HelperWorld::new(7);world.research_bid=bid;
    let egg=world.items.iter_mut().find(|row|row["id"]==802).unwrap();egg["base_id"]=json!(bid);egg["quantity"]=json!(2);
    if !claim {world.egg["sprite_hatchs"][0]=json!({"id":1,"is_open":1,"state":0,"do_id":0,"all_end_time":0});}
    world
}
async fn new_round_mature(bid:u32,claim:bool) {
    let f=helper_fixture(json!({"egg_switch":1}),7,None,NOW).await;let run=run_helper_fixture(f,research_world(bid,claim),if claim{HelperFault::ClaimRestartMature}else{HelperFault::NewRoundMature}).await;
    let result=run.result.unwrap();
    #[cfg(all(test,windows))]eprintln!("[helper-research-original-result] bid={bid} claim={claim} kind={:?} done={} commands={:?} writes={} responses={:?} research_start={:?}",result.kind,result.done,run.trace.commands,run.trace.writes.len(),run.trace.responses,run.trace.research_start);
    assert_eq!(result.kind,if claim{Kind::Completed}else{Kind::Ready},"bid={bid}/claim={claim}: {result:#?}");assert_eq!(result.done,usize::from(claim));assert_eq!(run.trace.writes.len(),1);
    // Each original query/mutation remains below six seconds. The original
    // after-snapshot's fifteen-second cap is enforced by the actual producer.
    assert!(run.trace.responses.iter().all(|(_,elapsed)|*elapsed<Duration::from_secs(6)),"{:?}",run.trace.responses);
    let original_start=run.trace.research_start.unwrap();let rows=helper_rows(&run.source.join("diamond_spending.sqlite3"));let row=&rows[0];assert_eq!(rows.len(),1);assert_eq!(row["state"],"complete");
    let facts=&row["known"]["facts"];let started=&facts["researchStarted"][0];let duration=match bid{10601=>5,10602=>10,10603=>15,_=>unreachable!()};
    assert_eq!(facts["researchStarted"].as_array().unwrap().len(),1);assert_eq!(started["item"],bid);assert_eq!(started["durationSeconds"],duration);assert_eq!(started["maturedBeforeAfter"],true);
    assert_eq!(started["startTime"],original_start.0);assert_eq!(started["endTime"],original_start.1);assert_eq!(original_start.1-original_start.0,duration);
    assert!(started["beforeClock"].as_u64().unwrap()<=u64::from(original_start.0));assert!(started["afterClock"].as_u64().unwrap()>=u64::from(original_start.1));
    assert_eq!(facts["after"]["egg"]["sprite_hatchs"][0]["state"],2);assert_eq!(facts["after"]["egg"]["sprite_hatchs"][0]["do_id"],bid);assert_eq!(facts["eggsStarted"][bid.to_string()],1);
    assert_eq!(facts["researchNaturallyMatured"],json!([]));assert_eq!(facts["researchClaimed"].as_array().unwrap().len(),usize::from(claim));assert_eq!(facts["productiveCategories"],usize::from(claim));
    assert_eq!(row["known"]["after"].as_array().unwrap().iter().filter(|packet|packet["command"]==1199).count(),2);
    if claim {assert_eq!(facts["researchClaimed"][0]["restarted"],true);assert_eq!(facts["awards"]["111001"],1);}else{assert_eq!(facts["awards"],json!({}));}
}
#[tokio::test]
async fn helper_r3_h3_empty_original_slot_starts_then_matures_with_real_5_10_15_second_clock_boundaries() {
    for bid in [10601,10602,10603] {new_round_mature(bid,false).await;}
}
#[tokio::test]
async fn helper_r3_h3_matured_claim_restarts_then_matures_again_without_second_claim_for_5_10_15_seconds() {
    for bid in [10601,10602,10603] {new_round_mature(bid,true).await;}
}
#[tokio::test]
async fn helper_r3_h3_new_round_maturity_rejects_early_clock_wrong_end_item_slot_purchase_and_speedup() {
    for fault in [HelperFault::NewRoundEarly,HelperFault::NewRoundWrongEnd,HelperFault::NewRoundWrongItem,HelperFault::NewRoundWrongSlot,HelperFault::NewRoundPurchase,HelperFault::NewRoundSpeedup] {
        let run=run_helper_fixture(helper_fixture(json!({"egg_switch":1}),7,None,NOW).await,research_world(10601,false),fault).await;
        let result=run.result.unwrap();assert_eq!(result.kind,Kind::Pending,"{fault:?}: {result:#?}");assert_eq!(result.done,0);assert_eq!(run.trace.writes.len(),1);let rows=helper_rows(&run.source.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),1);assert_ne!(rows[0]["state"],"complete");assert!(rows[0]["prefix"].is_null());
    }
}
async fn actual_donation_gap(fault:HelperFault,expected10:u32,expected16:u32) -> HelperRun {
    let run=run_helper_fixture(helper_fixture_guild(json!({"dj_2":true,"guild_donate":1}),7,None,NOW,3).await,HelperWorld::new(7),fault).await;
    let result=run.result.as_ref().unwrap();assert_eq!(result.kind,Kind::Pending,"{fault:?}: {result:#?}");assert_eq!(result.done,1);assert_eq!(run.trace.writes.len(),1);
    let rows=helper_rows(&run.source.join("diamond_spending.sqlite3"));let row=&rows[0];assert_eq!(rows.len(),1);assert_eq!(row["state"],"ack_prefix");assert!(row["known"].is_null());
    let facts=&row["prefix"]["facts"];assert_eq!(facts["categories"][4]["item_list"],json!([{"item_bid":10,"item_num":100},{"item_bid":16,"item_num":50}]));
    assert_eq!(facts["fixedDonationRewards"],json!({"10":100,"16":50}));assert_eq!(facts["confirmedCategories"],json!([1]));assert_eq!(facts["unresolvedCategories"],json!([4]));assert_eq!(facts["partial"],true);
    assert_eq!(facts["actualDonationRewards"].get("10").and_then(Value::as_u64).unwrap_or(0),u64::from(expected10));assert_eq!(facts["actualDonationRewards"].get("16").and_then(Value::as_u64).unwrap_or(0),u64::from(expected16));
    assert_eq!(facts["after"]["assets"]["guild"].as_u64().unwrap()-facts["before"]["assets"]["guild"].as_u64().unwrap(),u64::from(expected10));assert_eq!(facts["after"]["guild"]["exp"].as_u64().unwrap()-facts["before"]["guild"]["exp"].as_u64().unwrap(),u64::from(expected16));
    assert_eq!(facts["awards"]["1"],200);assert_eq!(facts["diamondSpent"],20);assert_eq!(facts["coinSpent"],20000);assert_eq!(facts["actualDeliveredAwards"]["1"],200);
    assert_eq!(row["prefix"]["after"].as_array().unwrap().last().unwrap()["sequence"],row["prefix"]["history"].as_array().unwrap().last().unwrap()["sequence"]);
    let db=Connection::open_with_flags(run.source.join("diamond_spending.sqlite3"),OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();let ledger:(String,Option<i64>)=db.query_row("SELECT state,spent FROM entries",[],|row|Ok((row.get(0)?,row.get(1)?))).unwrap();assert_eq!(ledger,("pending".into(),None));drop(db);
    run
}
#[tokio::test]
async fn helper_r3_h4_ack_complete_actual_missing16_preserves_independent_paid_point_prefix() {actual_donation_gap(HelperFault::DonationActualMissing16,100,0).await;}
#[tokio::test]
async fn helper_r3_h4_ack_complete_actual_short16_preserves_independent_paid_point_prefix() {actual_donation_gap(HelperFault::DonationActualShort16,100,49).await;}
#[tokio::test]
async fn helper_r3_h4_ack_complete_actual_missing10_preserves_independent_paid_point_prefix() {actual_donation_gap(HelperFault::DonationActualMissing10,0,50).await;}
#[tokio::test]
async fn helper_r3_h4_ack_complete_actual_both_missing_preserves_independent_paid_point_prefix() {actual_donation_gap(HelperFault::DonationActualAllMissing,0,0).await;}
#[tokio::test]
async fn helper_r3_h4_actual_gap_original_prefix_replays_after_reopen_alias_new_day_and_source_update_refusal() {
    let run=actual_donation_gap(HelperFault::DonationActualMissing16,100,0).await;let path=run.source.join("diamond_spending.sqlite3");let before=fs::read(&path).unwrap();let old=helper_rows(&path);
    let alias=crate::spending::identity("new-original-alias","obug",7,"ns_300").unwrap();assert!(crate::economic::Journal::for_role(&path,&alias,7,"ns_300").unwrap().helper_pending().unwrap());
    assert!(run.settings.guildboss_replacement_guard().is_err());let next=run.root.path().join("other-source");fs::create_dir(&next).unwrap();fs::write(next.join("task_params.json"),b"{}").unwrap();assert!(run.settings.import_folder(run.settings.snapshot().unwrap().revision.as_deref(),&next).is_err());
    let f=helper_fixture(json!({"dj_2":true,"guild_donate":1}),7,Some(run.source.clone()),NOW+86400).await;let reopened=run_helper_fixture(f,HelperWorld::new(7),HelperFault::None).await;assert_eq!(reopened.result.unwrap().kind,Kind::Pending);assert!(reopened.trace.commands.is_empty());assert_eq!(helper_rows(&path),old);assert_eq!(fs::read(&path).unwrap(),before);
    assert_eq!(old[0]["prefix"]["facts"]["productiveCategories"],1);assert_eq!(old[0]["prefix"]["facts"]["confirmedCategories"],json!([1]));assert!(reopened.settings.guildboss_replacement_guard().is_err());
}
#[tokio::test]
async fn helper_r3_h4_donation_gap_cannot_mask_extra_debit_or_missing_independent_point_delivery() {
    for fault in [HelperFault::DonationActualMissing16ExtraDebit,HelperFault::DonationActualMissing16PointMissing] {
        let run=run_helper_fixture(helper_fixture_guild(json!({"dj_2":true,"guild_donate":1}),7,None,NOW,3).await,HelperWorld::new(7),fault).await;let result=run.result.unwrap();assert_eq!(result.kind,Kind::Pending);assert_eq!(result.done,0);assert_eq!(run.trace.writes.len(),1);let rows=helper_rows(&run.source.join("diamond_spending.sqlite3"));assert_eq!(rows[0]["state"],"ack");assert!(rows[0]["prefix"].is_null());assert!(rows[0]["known"].is_null());
    }
}
