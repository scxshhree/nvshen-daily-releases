//! Test-only receiver: invokes the original saved GS producer, not a receipt DTO.
use super::*;
pub(crate) async fn receive(donor:&Path,rid:u32,epoch:u32){
    let original=super::super::festivalclaim_native_tests::crossarena_current::revision2::canonical(donor,"crossarena_attempts_v1");
    let donor_bytes=fs::read(donor).unwrap();
    let mut value=options();value["claim"]=json!(false);value["challenge"]=json!(true);value["max_actions"]=json!(1);
    let f=fixture_alias(value,rid,None,epoch,"gs-crossarena-r2-alias").await;
    let destination=f.source.join("diamond_spending.sqlite3");fs::copy(donor,&destination).unwrap();
    let mut world=World::new(rid);world.now=epoch;world.state["count_time"]=json!(epoch-100);world.state["end_time"]=json!(epoch+86400);
    let run=execute(f,world,Fault::None).await;
    assert_eq!(run.batch.as_ref().unwrap().results[0].done,usize::from(rid==9),"{:?}",run.batch.as_ref().unwrap().results[0]);
    assert_eq!(run.trace.writes.len(),usize::from(rid==9));assert!(run.trace.controls.is_empty());
    if rid==9{assert_eq!(rows(&destination).last().unwrap()["state"],"complete");}
    assert_eq!(super::super::festivalclaim_native_tests::crossarena_current::revision2::canonical(&destination,"crossarena_attempts_v1"),original);
    assert_eq!(fs::read(donor).unwrap(),donor_bytes);
}
