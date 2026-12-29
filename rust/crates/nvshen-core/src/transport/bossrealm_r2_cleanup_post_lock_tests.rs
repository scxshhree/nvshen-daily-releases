use super::*;
use crate::transport::recruit_native_read::action::tests::arena235_tests::bossrealm_native_tests::post_lock_fixture as locked;
#[tokio::test]async fn bossrealm_r2_cleanup_late_nonboss_original_pending_in_new_sql_wait_has_zero_mutation_bytes(){
    let(_root,native)=locked::original_native("guildbox_attempts_v1",7).await;let mut f=Fixture::new().await;let armed=locked::arm("cleanup-lease-before-lock",locked::Change::Foreign(native));
    let run=f.run(World::full(21),Fault::None).await;armed.completed();assert_eq!(run.trace.commands.iter().filter(|command|**command==11076).count(),0);assert!(!run.result.as_ref().is_ok_and(|report|report.settled));
}
#[tokio::test]async fn bossrealm_r2_cleanup_own_wire_raw_after_old_final_check_cannot_cross_new_locked_socket(){
    let mut f=Fixture::new().await;let armed=locked::arm("cleanup-lease-before-lock",locked::Change::OwnRaw{table:"recruit_cleanup_attempts_v1",column:"wire_json"});
    let run=f.run(World::full(21),Fault::None).await;armed.completed();assert_eq!(run.trace.commands.iter().filter(|command|**command==11076).count(),0);assert!(!run.result.as_ref().is_ok_and(|report|report.settled));
}
#[tokio::test]async fn bossrealm_r2_cleanup_other_role_nonboss_wait_commit_preserves_original_delivery(){
    let(_root,native)=locked::original_native("guildbox_attempts_v1",8).await;let mut f=Fixture::new().await;let armed=locked::arm("cleanup-lease-before-lock",locked::Change::Foreign(native));
    let run=f.run(World::full(21),Fault::None).await;armed.completed();assert_eq!(run.trace.commands.iter().filter(|command|**command==11076).count(),1);assert!(run.result.as_ref().is_ok_and(|report|report.settled));
}

// Combined BOSS+Endless table matrix; current native producer unchanged.
#[tokio::test]async fn endless_co_cleanup_late_nonboss_original_pending_in_new_sql_wait_has_zero_mutation_bytes(){
    let(_root,native)=locked::original_endless(7).await;let mut f=Fixture::new().await;let armed=locked::arm("cleanup-lease-before-lock",locked::Change::Foreign(native));
    let run=f.run(World::full(21),Fault::None).await;armed.completed();assert_eq!(run.trace.commands.iter().filter(|command|**command==11076).count(),0);assert!(!run.result.as_ref().is_ok_and(|report|report.settled));
}
#[tokio::test]async fn endless_co_cleanup_other_role_nonboss_wait_commit_preserves_original_delivery(){
    let(_root,native)=locked::original_endless(8).await;let mut f=Fixture::new().await;let armed=locked::arm("cleanup-lease-before-lock",locked::Change::Foreign(native));
    let run=f.run(World::full(21),Fault::None).await;armed.completed();assert_eq!(run.trace.commands.iter().filter(|command|**command==11076).count(),1);assert!(run.result.as_ref().is_ok_and(|report|report.settled));
}
