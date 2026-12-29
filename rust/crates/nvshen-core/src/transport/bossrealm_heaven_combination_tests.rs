//! Reverse Boss/current-domain same-role native integration, UNRUN.
use super::*;
async fn boss_original(rid:u32)->(tempfile::TempDir,PathBuf){super::super::bossrealm_native_tests::bossrealm_pending_for_bossrealm(rid).await}
fn copy_boss(from:&Path,to:&Path){super::super::bossrealm_native_tests::copy_bossrealm_combination_table(from,to,"bossrealm_attempts_v1")}
#[tokio::test]
async fn heaven_bossrealm_combination_unknown_same_role_alias_stops_real_saved_service_before_write(){
    let(_root,original)=boss_original(7).await;let f=heaven_fixture(only_heaven("chapter"),7,None,NOW).await;let path=f.source.join("diamond_spending.sqlite3");copy_boss(&original,&path);
    let run=run_heaven(f,HeavenWorld::new(7),HeavenFault::None).await;assert_eq!(run.batch.as_ref().unwrap().results[0].done,0);assert!(run.trace.writes.is_empty());
    assert!(run.settings.guildboss_replacement_guard().is_err());
}
#[tokio::test]
async fn heaven_bossrealm_combination_other_role_unknown_preserves_current_real_native_delivery(){
    let(_root,original)=boss_original(8).await;let f=heaven_fixture(only_heaven("chapter"),7,None,NOW).await;let path=f.source.join("diamond_spending.sqlite3");copy_boss(&original,&path);
    let run=run_heaven(f,HeavenWorld::new(7),HeavenFault::None).await;assert!(run.batch.as_ref().unwrap().results[0].done>0);assert!(!run.trace.writes.is_empty());
    assert!(run.settings.guildboss_replacement_guard().is_err());
}
#[tokio::test]
async fn heaven_bossrealm_combination_late_original_unknown_after_wire_commit_blocks_actual_socket(){
    let(_root,original)=boss_original(7).await;let f=heaven_fixture(only_heaven("chapter"),7,None,NOW).await;let target=f.source.join("diamond_spending.sqlite3");
    crate::transport::heaven_native::set_test_hook("before-socket-enter",Box::new(move|_|copy_boss(&original,&target)));
    let run=run_heaven(f,HeavenWorld::new(7),HeavenFault::None).await;assert_eq!(run.batch.as_ref().unwrap().results[0].done,0);assert!(run.trace.writes.is_empty());
    assert!(run.settings.guildboss_replacement_guard().is_err());
}
