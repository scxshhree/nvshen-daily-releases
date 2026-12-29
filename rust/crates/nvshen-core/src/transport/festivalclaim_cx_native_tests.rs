//! Current-CX saved service integration with the one original reward Fence.
use super::*;

#[tokio::test]
async fn festivalclaim_cx_actual_generic_and_composite_idle_keep_closed_delivery_and_one_update_fence(){
    for tag in ["generic","idle"]{
        let run=public(fixture(params(tag,false),7,NOW,None).await,World::new(tag,7,NOW),Fault::None).await;
        let result=&run.batch.as_ref().unwrap().results[0];assert_eq!(result.kind,Kind::Completed,"{}",result.detail);assert_eq!(result.done,1);assert_eq!(run.trace.writes.len(),1);
        let db=Connection::open_with_flags(&run.free,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        let(before,after):(String,String)=db.query_row("SELECT before_json,after_json FROM free_reward_receipts WHERE state='confirmed'",[],|row|Ok((row.get(0)?,row.get(1)?))).unwrap();drop(db);
        let before:Value=serde_json::from_str(&before).unwrap();let after:Value=serde_json::from_str(&after).unwrap();assert_eq!(before[crate::receipts::ordinary::ORIGIN_KEY]["schema"],2);
        let delivery=if tag=="idle"{assert_eq!(after["poolResetConfirmed"],true);&after["compositeDelivery"]}else{&after["delivery"]};
        assert_eq!(delivery["allLootVerified"],true);assert_eq!(delivery["after"]["cursor"],delivery["through"]);
        let settings=run.root.path().join("settings.protected");let original=fs::read(&run.free).unwrap();
        let fence=crate::receipts::Journal::replacement_guard_for_settings(&settings).unwrap().unwrap();fence.recheck().unwrap();let physical=fence.physical_identity().unwrap();assert_eq!(physical["exists"],true);drop(fence);
        let parent=run.settings.guildboss_replacement_guard().unwrap();let capsule=parent.update_source().unwrap();assert_eq!(capsule["rewardJournalIdentity"],physical);assert_eq!(capsule["freeRewardIdentity"],physical);drop(parent);
        let serialized=serde_json::to_vec(&capsule).unwrap();let decoded:Value=serde_json::from_slice(&serialized).unwrap();let child=crate::settings::Store::guildboss_update_replacement_guard(&decoded).unwrap();child.recheck().unwrap();assert_eq!(child.update_source().unwrap(),capsule);drop(child);
        assert_eq!(fs::read(&run.free).unwrap(),original);
    }
}
