//! Real old typed sender after new SQL wait; no Boss table is present.
use super::*;
use super::super::bossrealm_native_tests::post_lock_fixture as locked;
#[tokio::test]
async fn bossrealm_r2_pyramid_late_nonboss_alias_during_new_lease_wait_blocks_original_socket(){
    for point in ["pyramid-lease-before-lock"]{
        let(_root,native)=locked::original_native("guildbox_attempts_v1",7).await;let f=fixture(options(),7,None,NOW).await;
        let armed=locked::arm(point,locked::Change::Foreign(native));let run=public(f,World::new(7),Fault::None).await;armed.completed();
        assert_eq!(run.batch.as_ref().unwrap().results[0].done,0);assert_eq!(run.trace.writes.len(),usize::from(point.contains("control")));
        
    }
}
#[tokio::test]
async fn bossrealm_r2_pyramid_own_raw_changed_during_new_lease_wait_blocks_original_socket(){
    for point in ["pyramid-lease-before-lock"]{let f=fixture(options(),7,None,NOW).await;let armed=locked::arm(point,locked::Change::OwnRaw{table:"pyramid_attempts_v1",column:"record_json"});
        let run=public(f,World::new(7),Fault::None).await;armed.completed();assert_eq!(run.batch.as_ref().unwrap().results[0].done,0);assert_eq!(run.trace.writes.len(),usize::from(point.contains("control")));
    }
}
#[tokio::test]
async fn bossrealm_r2_pyramid_other_role_nonboss_commit_during_new_wait_keeps_original_delivery(){
    for point in ["pyramid-lease-before-lock"]{let(_root,native)=locked::original_native("guildbox_attempts_v1",8).await;let f=fixture(options(),7,None,NOW).await;
        let armed=locked::arm(point,locked::Change::Foreign(native));let run=public(f,World::new(7),Fault::None).await;armed.completed();assert!(run.batch.as_ref().unwrap().results[0].done>0);assert!(run.trace.writes.len()>0);
    }
}

// Combined BOSS+Endless table matrix; current native producer unchanged.
#[tokio::test]
async fn endless_co_pyramid_late_nonboss_alias_during_new_lease_wait_blocks_original_socket(){
    for point in ["pyramid-lease-before-lock"]{
        let(_root,native)=locked::original_endless(7).await;let f=fixture(options(),7,None,NOW).await;
        let armed=locked::arm(point,locked::Change::Foreign(native));let run=public(f,World::new(7),Fault::None).await;armed.completed();
        assert_eq!(run.batch.as_ref().unwrap().results[0].done,0);assert_eq!(run.trace.writes.len(),usize::from(point.contains("control")));
        
    }
}
#[tokio::test]
async fn endless_co_pyramid_other_role_nonboss_commit_during_new_wait_keeps_original_delivery(){
    for point in ["pyramid-lease-before-lock"]{let(_root,native)=locked::original_endless(8).await;let f=fixture(options(),7,None,NOW).await;
        let armed=locked::arm(point,locked::Change::Foreign(native));let run=public(f,World::new(7),Fault::None).await;armed.completed();assert!(run.batch.as_ref().unwrap().results[0].done>0);assert!(run.trace.writes.len()>0);
    }
}
