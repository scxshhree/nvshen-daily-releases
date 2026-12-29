//! Actual saved service/Actor/TCP cases for the original task-scoped legacy fence.
use super::*;
fn old_block(source:&Path,rid:u32,key:&str)->Vec<u8>{
    let identity=crate::spending::identity("recruit71","gjx",rid,"ns_300").unwrap();
    let raw=serde_json::to_vec(&json!({"schema":1,"enabled":false,"roles":{
        (identity):{"daily_blocked":{(key):"original unknown"}}
    }})).unwrap();fs::write(source.join("unattended.json"),&raw).unwrap();raw
}
#[tokio::test]
async fn endless_ct_original_both_legacy_aliases_stop_full_mode_before_role_clock_or_actor_reads_across_day(){
    for key in ["endless2","endless"]{
        let fixture=endless2_fixture(full_options(),7,None,NOW).await;
        let raw=old_block(&fixture.source,7,key);let source=fixture.source.clone();
        let run=run_endless2(fixture,EndlessWorld::new(7,crate::endless2::Mode::Full),EndlessFault::FullDirect1).await;
        assert!(run.batch.is_err()||run.batch.as_ref().is_ok_and(|batch|batch.results[0].kind==Kind::Failed));
        assert!(run.trace.commands.is_empty());assert!(run.trace.writes.is_empty());
        assert_eq!(fs::read(source.join("unattended.json")).unwrap(),raw);
        assert!(endless2_rows(&source.join("diamond_spending.sqlite3")).is_empty());
        let next=endless2_fixture(full_options(),7,Some(source.clone()),NOW+86400).await;
        let run=run_endless2(next,EndlessWorld::new(7,crate::endless2::Mode::Full),EndlessFault::FullDirect1).await;
        assert!(run.trace.commands.is_empty());assert!(run.trace.writes.is_empty());
        assert_eq!(fs::read(source.join("unattended.json")).unwrap(),raw);
    }
}
#[tokio::test]
async fn endless_ct_unrelated_task_unknown_keeps_original_full_sender_usable_and_history_unchanged(){
    let fixture=endless2_fixture(full_options(),7,None,NOW).await;
    let raw=old_block(&fixture.source,7,"sign");
    let run=run_endless2(fixture,EndlessWorld::new(7,crate::endless2::Mode::Full),EndlessFault::FullDirect1).await;
    let result=&run.batch.as_ref().unwrap().results[0];assert_eq!(result.kind,Kind::Completed);assert_eq!(result.done,1);
    assert_eq!(run.trace.writes.iter().filter(|(command,_)|*command==23901).count(),1);
    assert_eq!(endless2_rows(&run.source.join("diamond_spending.sqlite3"))[0]["state"],"complete");
    assert_eq!(fs::read(run.source.join("unattended.json")).unwrap(),raw);
}
#[tokio::test]
async fn endless_ct_other_role_old_alias_unknown_does_not_become_a_global_history_fence(){
    let fixture=endless2_fixture(full_options(),8,None,NOW).await;
    let raw=old_block(&fixture.source,7,"endless2");
    let run=run_endless2(fixture,EndlessWorld::new(8,crate::endless2::Mode::Full),EndlessFault::FullDirect1).await;
    let result=&run.batch.as_ref().unwrap().results[0];assert_eq!(result.kind,Kind::Completed);assert_eq!(result.done,1);
    assert_eq!(run.trace.writes.iter().filter(|(command,_)|*command==23901).count(),1);
    assert_eq!(fs::read(run.source.join("unattended.json")).unwrap(),raw);
}
