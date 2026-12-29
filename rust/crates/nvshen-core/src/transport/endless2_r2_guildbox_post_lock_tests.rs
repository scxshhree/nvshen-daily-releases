//! Real old typed sender after new SQL wait; no Endless table is present.
use super::*;
use crate::transport::recruit_native_read::action::tests::arena235_tests::endless2_native_tests::post_lock_fixture as locked;
#[tokio::test]
async fn endless2_r2_guildbox_late_nonboss_alias_during_new_lease_wait_blocks_original_socket(){
    for point in ["guildbox-lease-before-lock"]{
        let(_root,native)=locked::original_native("pyramid_attempts_v1",7).await;let f=box_fixture(box_options(true,false),7,None,NOW).await;
        let armed=locked::arm(point,locked::Change::Foreign(native));let run=run_box(f,BoxWorld::new(7,2),BoxFault::None).await;armed.completed();
        assert_eq!(run.batch.as_ref().unwrap().results[0].done,0);assert_eq!(run.trace.writes.len(),usize::from(point.contains("control")));
        
    }
}
#[tokio::test]
async fn endless2_r2_guildbox_own_raw_changed_during_new_lease_wait_blocks_original_socket(){
    for point in ["guildbox-lease-before-lock"]{let f=box_fixture(box_options(true,false),7,None,NOW).await;let armed=locked::arm(point,locked::Change::OwnRaw{table:"guildbox_attempts_v1",column:"record_json"});
        let run=run_box(f,BoxWorld::new(7,2),BoxFault::None).await;armed.completed();assert_eq!(run.batch.as_ref().unwrap().results[0].done,0);assert_eq!(run.trace.writes.len(),usize::from(point.contains("control")));
    }
}
#[tokio::test]
async fn endless2_r2_guildbox_other_role_nonboss_commit_during_new_wait_keeps_original_delivery(){
    for point in ["guildbox-lease-before-lock"]{let(_root,native)=locked::original_native("pyramid_attempts_v1",8).await;let f=box_fixture(box_options(true,false),7,None,NOW).await;
        let armed=locked::arm(point,locked::Change::Foreign(native));let run=run_box(f,BoxWorld::new(7,2),BoxFault::None).await;armed.completed();assert!(run.batch.as_ref().unwrap().results[0].done>0);assert!(run.trace.writes.len()>0);
    }
}
