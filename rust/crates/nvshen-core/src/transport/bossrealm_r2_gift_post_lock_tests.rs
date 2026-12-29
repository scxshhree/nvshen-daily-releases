//! Real old typed sender after new SQL wait; no Boss table is present.
use super::*;
use super::super::bossrealm_native_tests::post_lock_fixture as locked;
#[tokio::test]
async fn bossrealm_r2_gift_late_nonboss_alias_during_new_lease_wait_blocks_original_socket(){
    for point in ["gift-lease-before-lock"]{
        let(_root,native)=locked::original_native("guildbox_attempts_v1",7).await;let f=gift_fixture(gift_options(1),7).await;
        let armed=locked::arm(point,locked::Change::Foreign(native));let run=public_gift(f,GiftWorld::new(7,1,17210),Fault::None).await;armed.completed();
        assert_eq!(run.batch.as_ref().unwrap().results[0].done,0);assert_eq!(run.trace.uses.len(),usize::from(point.contains("control")));
        
    }
}
#[tokio::test]
async fn bossrealm_r2_gift_own_raw_changed_during_new_lease_wait_blocks_original_socket(){
    for point in ["gift-lease-before-lock"]{let f=gift_fixture(gift_options(1),7).await;let armed=locked::arm(point,locked::Change::OwnRaw{table:"usegift_attempts_v1",column:"record_json"});
        let run=public_gift(f,GiftWorld::new(7,1,17210),Fault::None).await;armed.completed();assert_eq!(run.batch.as_ref().unwrap().results[0].done,0);assert_eq!(run.trace.uses.len(),usize::from(point.contains("control")));
    }
}
#[tokio::test]
async fn bossrealm_r2_gift_other_role_nonboss_commit_during_new_wait_keeps_original_delivery(){
    for point in ["gift-lease-before-lock"]{let(_root,native)=locked::original_native("guildbox_attempts_v1",8).await;let f=gift_fixture(gift_options(1),7).await;
        let armed=locked::arm(point,locked::Change::Foreign(native));let run=public_gift(f,GiftWorld::new(7,1,17210),Fault::None).await;armed.completed();assert!(run.batch.as_ref().unwrap().results[0].done>0);assert!(run.trace.uses.len()>0);
    }
}

// Combined BOSS+Endless table matrix; current native producer unchanged.
#[tokio::test]
async fn endless_co_gift_late_nonboss_alias_during_new_lease_wait_blocks_original_socket(){
    for point in ["gift-lease-before-lock"]{
        let(_root,native)=locked::original_endless(7).await;let f=gift_fixture(gift_options(1),7).await;
        let armed=locked::arm(point,locked::Change::Foreign(native));let run=public_gift(f,GiftWorld::new(7,1,17210),Fault::None).await;armed.completed();
        assert_eq!(run.batch.as_ref().unwrap().results[0].done,0);assert_eq!(run.trace.uses.len(),usize::from(point.contains("control")));
        
    }
}
#[tokio::test]
async fn endless_co_gift_other_role_nonboss_commit_during_new_wait_keeps_original_delivery(){
    for point in ["gift-lease-before-lock"]{let(_root,native)=locked::original_endless(8).await;let f=gift_fixture(gift_options(1),7).await;
        let armed=locked::arm(point,locked::Change::Foreign(native));let run=public_gift(f,GiftWorld::new(7,1,17210),Fault::None).await;armed.completed();assert!(run.batch.as_ref().unwrap().results[0].done>0);assert!(run.trace.uses.len()>0);
    }
}
