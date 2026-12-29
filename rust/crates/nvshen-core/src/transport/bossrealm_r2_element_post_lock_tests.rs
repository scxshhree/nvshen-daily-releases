//! Real old typed sender after new SQL wait; no Boss table is present.
use super::*;
use super::super::bossrealm_native_tests::post_lock_fixture as locked;
#[tokio::test]
async fn bossrealm_r2_element_late_nonboss_alias_during_new_lease_wait_blocks_original_socket(){
    for point in ["element-lease-before-lock","element-control-lease-before-lock"]{
        let(_root,native)=locked::original_native("guildbox_attempts_v1",7).await;let f=element_fixture(element_options(),7,None,NOW).await;
        let armed=locked::arm(point,locked::Change::Foreign(native));let run=run_element(f,ElementWorld::new(7),ElementFault::None).await;armed.completed();
        assert_eq!(run.batch.as_ref().unwrap().results[0].done,0);assert_eq!(run.trace.writes.len(),usize::from(point.contains("control")));
        assert!(run.trace.controls.is_empty());
    }
}
#[tokio::test]
async fn bossrealm_r2_element_own_raw_changed_during_new_lease_wait_blocks_original_socket(){
    for point in ["element-lease-before-lock","element-control-lease-before-lock"]{let f=element_fixture(element_options(),7,None,NOW).await;let armed=locked::arm(point,locked::Change::OwnRaw{table:"element_attempts_v1",column:"record_json"});
        let run=run_element(f,ElementWorld::new(7),ElementFault::None).await;armed.completed();assert_eq!(run.batch.as_ref().unwrap().results[0].done,0);assert_eq!(run.trace.writes.len(),usize::from(point.contains("control")));
    }
}
#[tokio::test]
async fn bossrealm_r2_element_other_role_nonboss_commit_during_new_wait_keeps_original_delivery(){
    for point in ["element-lease-before-lock","element-control-lease-before-lock"]{let(_root,native)=locked::original_native("guildbox_attempts_v1",8).await;let f=element_fixture(element_options(),7,None,NOW).await;
        let armed=locked::arm(point,locked::Change::Foreign(native));let run=run_element(f,ElementWorld::new(7),ElementFault::None).await;armed.completed();assert!(run.batch.as_ref().unwrap().results[0].done>0);assert!(run.trace.writes.len()>0);
    }
}

#[tokio::test]async fn bossrealm_r2_element_new_main_and_control_sql_wait_replays_late_original_pyramid_alias(){
    for point in ["element-lease-before-lock","element-control-lease-before-lock"]{
        let(_root,native)=locked::original_native("pyramid_attempts_v1",7).await;let f=element_fixture(element_options(),7,None,NOW).await;
        let armed=locked::arm(point,locked::Change::Foreign(native));let run=run_element(f,ElementWorld::new(7),ElementFault::None).await;armed.completed();
        assert_eq!(run.batch.as_ref().unwrap().results[0].done,0);assert_eq!(run.trace.writes.len(),usize::from(point.contains("control")));assert!(run.trace.controls.is_empty());
    }
}
#[tokio::test]async fn bossrealm_r2_element_new_main_and_control_sql_wait_allows_foreign_role_original_pyramid(){
    for point in ["element-lease-before-lock","element-control-lease-before-lock"]{
        let(_root,native)=locked::original_native("pyramid_attempts_v1",8).await;let f=element_fixture(element_options(),7,None,NOW).await;
        let armed=locked::arm(point,locked::Change::Foreign(native));let run=run_element(f,ElementWorld::new(7),ElementFault::None).await;armed.completed();
        assert_eq!(run.batch.as_ref().unwrap().results[0].done,1);assert_eq!(run.trace.writes.len(),1);
    }
}

#[tokio::test]async fn bossrealm_r2_element_new_wait_late_nonboss_after_first_complete_commit_keeps_native_prefix(){
    let(_root,native)=locked::original_native("guildbox_attempts_v1",7).await;let mut options=element_options();options["max_fight"]=json!(2);options["max_challenge"]=json!(2);
    let f=element_fixture(options,7,None,NOW).await;let path=f.source.join("diamond_spending.sqlite3");
    let armed=locked::arm_skipping("element-lease-before-lock",1,locked::Change::Foreign(native));let run=run_element(f,ElementWorld::new(7),ElementFault::None).await;armed.completed();
    assert_eq!(run.batch.as_ref().unwrap().results[0].done,1);assert_eq!(run.trace.writes.len(),1);let values=element_rows(&path);assert_eq!(values[0]["state"],"complete");
}

// Combined BOSS+Endless table matrix; current native producer unchanged.
#[tokio::test]
async fn endless_co_element_late_nonboss_alias_during_new_lease_wait_blocks_original_socket(){
    for point in ["element-lease-before-lock","element-control-lease-before-lock"]{
        let(_root,native)=locked::original_endless(7).await;let f=element_fixture(element_options(),7,None,NOW).await;
        let armed=locked::arm(point,locked::Change::Foreign(native));let run=run_element(f,ElementWorld::new(7),ElementFault::None).await;armed.completed();
        assert_eq!(run.batch.as_ref().unwrap().results[0].done,0);assert_eq!(run.trace.writes.len(),usize::from(point.contains("control")));
        assert!(run.trace.controls.is_empty());
    }
}
#[tokio::test]
async fn endless_co_element_other_role_nonboss_commit_during_new_wait_keeps_original_delivery(){
    for point in ["element-lease-before-lock","element-control-lease-before-lock"]{let(_root,native)=locked::original_endless(8).await;let f=element_fixture(element_options(),7,None,NOW).await;
        let armed=locked::arm(point,locked::Change::Foreign(native));let run=run_element(f,ElementWorld::new(7),ElementFault::None).await;armed.completed();assert!(run.batch.as_ref().unwrap().results[0].done>0);assert!(run.trace.writes.len()>0);
    }
}
#[tokio::test]async fn endless_co_element_new_main_and_control_sql_wait_replays_late_original_pyramid_alias(){
    for point in ["element-lease-before-lock","element-control-lease-before-lock"]{
        let(_root,native)=locked::original_endless(7).await;let f=element_fixture(element_options(),7,None,NOW).await;
        let armed=locked::arm(point,locked::Change::Foreign(native));let run=run_element(f,ElementWorld::new(7),ElementFault::None).await;armed.completed();
        assert_eq!(run.batch.as_ref().unwrap().results[0].done,0);assert_eq!(run.trace.writes.len(),usize::from(point.contains("control")));assert!(run.trace.controls.is_empty());
    }
}
#[tokio::test]async fn endless_co_element_new_main_and_control_sql_wait_allows_foreign_role_original_pyramid(){
    for point in ["element-lease-before-lock","element-control-lease-before-lock"]{
        let(_root,native)=locked::original_endless(8).await;let f=element_fixture(element_options(),7,None,NOW).await;
        let armed=locked::arm(point,locked::Change::Foreign(native));let run=run_element(f,ElementWorld::new(7),ElementFault::None).await;armed.completed();
        assert_eq!(run.batch.as_ref().unwrap().results[0].done,1);assert_eq!(run.trace.writes.len(),1);
    }
}
#[tokio::test]async fn endless_co_element_new_wait_late_nonboss_after_first_complete_commit_keeps_native_prefix(){
    let(_root,native)=locked::original_endless(7).await;let mut options=element_options();options["max_fight"]=json!(2);options["max_challenge"]=json!(2);
    let f=element_fixture(options,7,None,NOW).await;let path=f.source.join("diamond_spending.sqlite3");
    let armed=locked::arm_skipping("element-lease-before-lock",1,locked::Change::Foreign(native));let run=run_element(f,ElementWorld::new(7),ElementFault::None).await;armed.completed();
    assert_eq!(run.batch.as_ref().unwrap().results[0].done,1);assert_eq!(run.trace.writes.len(),1);let values=element_rows(&path);assert_eq!(values[0]["state"],"complete");
}
