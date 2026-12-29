//! Real old typed sender after new SQL wait; no Boss table is present.
use super::*;
use super::super::arena235_tests::bossrealm_native_tests::post_lock_fixture as locked;
#[tokio::test]
async fn bossrealm_r2_guildboss_late_nonboss_alias_during_new_lease_wait_blocks_original_socket(){
    for point in ["guildboss-lease-before-lock","guildboss-control-lease-before-lock"]{
        let(_root,native)=locked::original_native("guildbox_attempts_v1",7).await;let f=fixture_guild(json!({"want":1,"buy_limit":0})).await;
        let armed=locked::arm(point,locked::Change::Foreign(native));let run=run_guild(f,{let mut world=World::new();world.dps=0;world},Fault::None).await;armed.completed();
        assert_eq!(run.report.as_ref().unwrap().fought as usize+run.report.as_ref().unwrap().swept as usize,0);assert_eq!(run.trace.attempts.len(),usize::from(point.contains("control")));
        
    }
}
#[tokio::test]
async fn bossrealm_r2_guildboss_own_raw_changed_during_new_lease_wait_blocks_original_socket(){
    for point in ["guildboss-lease-before-lock","guildboss-control-lease-before-lock"]{let f=fixture_guild(json!({"want":1,"buy_limit":0})).await;let armed=locked::arm(point,locked::Change::OwnRaw{table:"guildboss_attempts_v1",column:"record_json"});
        let run=run_guild(f,{let mut world=World::new();world.dps=0;world},Fault::None).await;armed.completed();assert_eq!(run.report.as_ref().unwrap().fought as usize+run.report.as_ref().unwrap().swept as usize,0);assert_eq!(run.trace.attempts.len(),usize::from(point.contains("control")));
    }
}
#[tokio::test]
async fn bossrealm_r2_guildboss_other_role_nonboss_commit_during_new_wait_keeps_original_delivery(){
    for point in ["guildboss-lease-before-lock","guildboss-control-lease-before-lock"]{let(_root,native)=locked::original_native("guildbox_attempts_v1",8).await;let f=fixture_guild(json!({"want":1,"buy_limit":0})).await;
        let armed=locked::arm(point,locked::Change::Foreign(native));let run=run_guild(f,{let mut world=World::new();world.dps=0;world},Fault::None).await;armed.completed();assert!(run.report.as_ref().unwrap().fought as usize+run.report.as_ref().unwrap().swept as usize>0);assert!(run.trace.attempts.len()>0);
    }
}

// Combined BOSS+Endless table matrix; current native producer unchanged.
#[tokio::test]
async fn endless_co_guildboss_late_nonboss_alias_during_new_lease_wait_blocks_original_socket(){
    for point in ["guildboss-lease-before-lock","guildboss-control-lease-before-lock"]{
        let(_root,native)=locked::original_endless(7).await;let f=fixture_guild(json!({"want":1,"buy_limit":0})).await;
        let armed=locked::arm(point,locked::Change::Foreign(native));let run=run_guild(f,{let mut world=World::new();world.dps=0;world},Fault::None).await;armed.completed();
        assert_eq!(run.report.as_ref().unwrap().fought as usize+run.report.as_ref().unwrap().swept as usize,0);assert_eq!(run.trace.attempts.len(),usize::from(point.contains("control")));
        
    }
}
#[tokio::test]
async fn endless_co_guildboss_other_role_nonboss_commit_during_new_wait_keeps_original_delivery(){
    for point in ["guildboss-lease-before-lock","guildboss-control-lease-before-lock"]{let(_root,native)=locked::original_endless(8).await;let f=fixture_guild(json!({"want":1,"buy_limit":0})).await;
        let armed=locked::arm(point,locked::Change::Foreign(native));let run=run_guild(f,{let mut world=World::new();world.dps=0;world},Fault::None).await;armed.completed();assert!(run.report.as_ref().unwrap().fought as usize+run.report.as_ref().unwrap().swept as usize>0);assert!(run.trace.attempts.len()>0);
    }
}
