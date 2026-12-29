//! Genuine saved service/Actor/TCP final collection tails; defined, never run here.
use super::*;

async fn tail_refusal(tag:&'static str){
    let fixture=fixture(params(tag,false),7,NOW,None).await;let raw=fs::read(fixture.source.join("task_params.json")).unwrap();let protected=fs::read(fixture.root.path().join("settings.protected")).unwrap();
    let run=public(fixture,World::new(tag,7,NOW),Fault::FinalCollectionGoldTail).await;
    let result=&run.batch.as_ref().unwrap().results[0];assert_eq!(result.kind,Kind::Pending,"{}",result.detail);assert_eq!(result.done,0);assert_eq!(run.trace.writes.len(),1);assert_eq!(run.trace.writes[0].0,if tag=="idle"{13018}else{16604});assert_eq!(run.trace.final_collection_tails,vec![vec![10301,10302,10305,10305]]);
    assert_eq!(rows(&run.free).len(),1);assert_eq!(rows(&run.free)[0].1,"attempted");let original_receipts=rows(&run.free);
    assert!(run.settings.guildboss_replacement_guard().is_err());let saved=run.settings.snapshot().unwrap();let replacement=run.root.path().join("new-source");fs::create_dir(&replacement).unwrap();fs::write(replacement.join("task_params.json"),b"{}").unwrap();assert!(run.settings.import_folder(saved.revision.as_deref(),&replacement).is_err());
    assert_eq!(fs::read(run.source.join("task_params.json")).unwrap(),raw);assert_eq!(fs::read(run.root.path().join("settings.protected")).unwrap(),protected);
    let again=public(fixture_as(params(tag,false),7,NOW+86400,Some((run.source.clone(),run.free.clone())),"tail-reopen-alias").await,World::new(tag,7,NOW+86400),Fault::None).await;
    assert!(again.trace.writes.is_empty());assert_eq!(rows(&run.free),original_receipts);assert!(again.batch.is_err()||again.batch.as_ref().is_ok_and(|batch|batch.results[0].done==0));
}
#[tokio::test]
async fn festivalclaim_r4_real_generic_final10302_then10305_debit_refund_before_quiet_keeps_sole_attempt_unknown(){tail_refusal("generic").await;}
#[tokio::test]
async fn festivalclaim_r4_real_idle_final10302_then10305_debit_refund_before_quiet_keeps_sole_attempt_unknown(){tail_refusal("idle").await;}
#[tokio::test]
async fn festivalclaim_r4_no_tail_normal_generic_idle_and_same_window_bag_supplements_still_confirm(){
    for tag in["generic","idle"]{for fault in[Fault::None,Fault::SameWindow10504,Fault::SameWindow10505]{
        let mut world=World::new(tag,7,NOW);world.bags.insert(10500,vec![item(10500,801,99110303,2)]);world.bags.insert(10501,vec![item(10501,802,99110304,3)]);
        let run=public(fixture(params(tag,false),7,NOW,None).await,world,fault).await;assert_eq!(run.batch.as_ref().unwrap().results[0].kind,Kind::Completed);assert_eq!(run.batch.as_ref().unwrap().results[0].done,1);assert_eq!(run.trace.writes.len(),1);assert!(run.trace.final_collection_tails.is_empty());assert_eq!(rows(&run.free)[0].1,"confirmed");
    }}
}
fn confirmed_delivery(run:&Run)->Value{
    let db=Connection::open_with_flags(&run.free,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();let raw:String=db.query_row("SELECT after_json FROM free_reward_receipts WHERE state='confirmed'",[],|row|row.get(0)).unwrap();let after:Value=serde_json::from_str(&raw).unwrap();if after["compositeDelivery"].is_null(){after["delivery"].clone()}else{after["compositeDelivery"].clone()}
}
#[tokio::test]
async fn festivalclaim_r4_harmless_final_collection_tail_is_in_actual_closed_cursor_and_continuous_delivery_history(){
    for tag in["generic","idle"]{
        let run=public(fixture(params(tag,false),7,NOW,None).await,World::new(tag,7,NOW),Fault::FinalCollectionBenignTail).await;assert_eq!(run.batch.as_ref().unwrap().results[0].done,1);assert_eq!(rows(&run.free)[0].1,"confirmed");assert_eq!(run.trace.final_collection_tails,vec![vec![10301,10302,10924]]);
        let delivery=confirmed_delivery(&run);assert_eq!(delivery["allLootVerified"],true);let through=delivery["through"].as_u64().unwrap();let final_window=delivery["completedReadWindows"].as_array().unwrap().iter().find(|window|window["command"]==10300&&window["through"]==through).unwrap();
        assert_eq!(delivery["after"]["cursor"],through);assert!(final_window["packets"].as_array().unwrap().iter().map(|packet|packet["sequence"].as_u64().unwrap()).max().unwrap()<through);
    }
}
#[tokio::test]
async fn festivalclaim_r4_real_collection_proof_reordered_or_duplicated_windows_refuse_before_consumption(){
    test_hooks::set("inventory-before-claim",Box::new(|scope|{
        let windows=scope.inventory_collections_for_test().unwrap();let mut reversed=windows.clone();reversed.reverse();assert!(scope.claim_inventory_collections(&reversed).is_err());
        let mut duplicate=windows.clone();duplicate[1]=duplicate[0].clone();assert!(scope.claim_inventory_collections(&duplicate).is_err());
        for window in &windows{let mut history=scope.native_history(window.floor(),window.through()).unwrap();history.pop();assert!(window.require(&history).is_err());}
    }));
    let run=public(fixture(params("generic",false),7,NOW,None).await,World::new("generic",7,NOW),Fault::None).await;assert_eq!(run.batch.as_ref().unwrap().results[0].done,1);assert_eq!(rows(&run.free)[0].1,"confirmed");
}
#[tokio::test]
async fn festivalclaim_r4_actual_same_collection_can_be_captured_once_and_reused_clone_cannot_authorize_inventory(){
    test_hooks::set("inventory-before-claim",Box::new(|scope|{
        let windows=scope.inventory_collections_for_test().unwrap();let original=crate::festivalclaim::Inventory::capture_completed(Codec::bundled().unwrap(),scope.admission().role(),scope,windows.clone()).unwrap();assert_eq!(original.cursor(),windows.last().unwrap().through());
        assert!(crate::festivalclaim::Inventory::capture_completed(Codec::bundled().unwrap(),scope.admission().role(),scope,windows).is_err());
    }));
    let run=public(fixture(params("generic",false),7,NOW,None).await,World::new("generic",7,NOW),Fault::None).await;assert_eq!(run.batch.as_ref().unwrap().results[0].done,0);assert!(run.trace.writes.is_empty());assert!(rows(&run.free).is_empty());
}
#[tokio::test]
async fn festivalclaim_r4_original_collection_proof_cannot_be_rebound_to_another_real_saved_stage_scope(){
    let retained=std::sync::Arc::new(std::sync::Mutex::new(None));let first=retained.clone();test_hooks::set("inventory-before-claim",Box::new(move|scope|{*first.lock().unwrap()=Some(scope.inventory_collections_for_test().unwrap());}));
    let donor=public(fixture(params("generic",false),7,NOW,None).await,World::new("generic",7,NOW),Fault::None).await;assert_eq!(donor.batch.as_ref().unwrap().results[0].done,1);
    let windows=retained.lock().unwrap().take().unwrap();test_hooks::set("inventory-before-claim",Box::new(move|scope|{assert!(windows.iter().all(|window|window.require_scope(scope).is_err()));assert!(scope.claim_inventory_collections(&windows).is_err());}));
    let run=public(fixture(params("generic",false),7,NOW,None).await,World::new("generic",7,NOW),Fault::None).await;assert_eq!(run.batch.as_ref().unwrap().results[0].done,1);assert_eq!(rows(&run.free)[0].1,"confirmed");
}
