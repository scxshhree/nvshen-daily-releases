//! Actual original service/Actor/TCP/Store/journal tests. UNCOMPILED/UNRUN.
use super::*;

fn packets_from_row(row:&Value)->Vec<Packet>{row["before"]["native"].as_array().unwrap().iter().map(|raw|Packet{
    sequence:raw["sequence"].as_u64().unwrap(),command:raw["command"].as_u64().unwrap()as u16,
    body:serde_json::from_value::<Vec<u8>>(raw["body"].clone()).unwrap().into(),tail:Vec::new().into(),data:Some(raw["data"].clone()),
}).collect()}
fn fixture_role()->crate::login::gateway::Role{crate::login::gateway::Role{rid:7,server_id:"ns_300".into(),name:"Fixture".into(),level:100}}

#[tokio::test]
async fn element_runtime_real_refresh_reads_keep_exact_raw_wires_all_old_business_and_commit(){
    let run=run_element(element_fixture(element_options(),7,None,NOW).await,ElementWorld::new(7),ElementFault::None).await;
    let batch=run.batch.unwrap();assert_eq!(batch.results[0].kind,Kind::Completed,"{}",batch.results[0].detail);assert_eq!(batch.results[0].done,1);
    let row=element_rows(&run.source.join("diamond_spending.sqlite3")).remove(0);assert_eq!(row["state"],"complete");
    let reads:Vec<crate::element::Read>=serde_json::from_value(row["before"]["reads"].clone()).unwrap();assert_eq!(reads.len(),15);
    assert_eq!(reads.iter().filter(|read|!read.preceding.is_empty()).map(|read|read.command).collect::<Vec<_>>(),vec![11025,11211,10300]);
    for read in reads.iter().filter(|read|!read.preceding.is_empty()){
        assert_eq!(read.preceding.len(),if read.command==10300{2}else{1});let clock=&read.preceding[0];assert_eq!(clock.command,1199);assert!(!clock.wire.is_empty());
        if read.command==10300{let state=&read.preceding[1];assert_eq!(state.command,25000);assert_eq!(state.floor,clock.through);assert_eq!(read.floor,state.through);}
        else{assert_eq!(read.floor,clock.through);}assert!(clock.through>clock.floor);
    }
    let packets=packets_from_row(&row);let observed=crate::element::native_snapshot(Codec::bundled().unwrap(),&fixture_role(),&packets,&reads).unwrap();
    assert_eq!(serde_json::to_value(observed.0).unwrap(),row["before"]["snapshot"]);
    let mut missing=reads.clone();missing[6].preceding.clear();assert!(crate::element::native_snapshot(Codec::bundled().unwrap(),&fixture_role(),&packets,&missing).is_err());
    let mut corrupt=reads.clone();corrupt[7].preceding[0].wire.clear();assert!(crate::element::native_snapshot(Codec::bundled().unwrap(),&fixture_role(),&packets,&corrupt).is_err());
    assert_eq!(run.trace.writes.len(),1);assert_eq!(run.trace.controls,vec![20028,20062]);
}
#[tokio::test]
async fn element_runtime_silent_primary_preparation_revalidates_each_fresh_native_business_observation(){
    let run=run_element(element_fixture(element_options(),7,None,NOW).await,ElementWorld::new(7),ElementFault::PrimarySilent).await;
    let batch=run.batch.unwrap();assert_eq!(batch.results[0].kind,Kind::Completed,"{}",batch.results[0].detail);assert_eq!(batch.results[0].done,1);
    assert_eq!(run.trace.commands.iter().filter(|command|**command==11000).count(),2);assert_eq!(run.trace.writes.len(),1);
    let row=element_rows(&run.source.join("diamond_spending.sqlite3")).remove(0);
    let reads:Vec<crate::element::Read>=serde_json::from_value(row["before"]["reads"].clone()).unwrap();assert_eq!(reads.len(),17);
    assert_eq!(reads[6].command,11025);assert_eq!(reads[6].floor,reads[6].through);assert_eq!(reads[7].command,1199);assert_eq!(reads[8].command,11000);
    assert_eq!(reads[8].preceding.iter().map(|read|read.command).collect::<Vec<_>>(),vec![25000,10500,10501,10502,10503]);
    for read in &reads[8].preceding{assert!(!read.wire.is_empty());assert!(read.through>read.floor);}
    let packets=packets_from_row(&row);let observed=crate::element::native_snapshot(Codec::bundled().unwrap(),&fixture_role(),&packets,&reads).unwrap();assert_eq!(serde_json::to_value(observed.0).unwrap(),row["before"]["snapshot"]);
    let mut missing=reads.clone();missing[8].preceding.pop();assert!(crate::element::native_snapshot(Codec::bundled().unwrap(),&fixture_role(),&packets,&missing).is_err());
    let mut forged=reads.clone();forged[8].preceding[0].wire.clear();assert!(crate::element::native_snapshot(Codec::bundled().unwrap(),&fixture_role(),&packets,&forged).is_err());
    assert_eq!(row["state"],"complete");
}
#[tokio::test]
async fn element_runtime_cancel_after_real_auxiliary_clock_never_creates_attempt_or_write(){
    crate::transport::element_native::set_test_hook("snapshot-clock-read",Box::new(|cancel|cancel.cancel()));
    let run=run_element(element_fixture(element_options(),7,None,NOW).await,ElementWorld::new(7),ElementFault::None).await;
    assert_eq!(run.batch.unwrap().results[0].kind,Kind::Failed);assert!(run.trace.writes.is_empty());
    assert!(element_rows(&run.source.join("diamond_spending.sqlite3")).is_empty());assert!(!run.trace.commands.contains(&11025));
    assert!(run.trace.commands.iter().filter(|command|**command==1199).count()>=2);
}
#[tokio::test]
async fn element_runtime_same_byte_source_replacement_after_real_auxiliary_clock_never_authorizes(){
    let fixture=element_fixture(element_options(),7,None,NOW).await;let source=fixture.source.clone();let raw=fs::read(source.join("task_params.json")).unwrap();
    crate::transport::element_native::set_test_hook("snapshot-clock-read",Box::new(move |_|equal_replace(&source.join("task_params.json"))));
    let run=run_element(fixture,ElementWorld::new(7),ElementFault::None).await;
    assert_eq!(run.batch.unwrap().results[0].kind,Kind::Failed);assert!(run.trace.writes.is_empty());assert!(element_rows(&run.source.join("diamond_spending.sqlite3")).is_empty());
    assert_eq!(fs::read(run.source.join("task_params.json")).unwrap(),raw);assert!(!run.trace.commands.contains(&11025));
}
#[tokio::test]
async fn element_runtime_real_auxiliary_clock_rollback_and_next_day_keep_original_scope(){
    for fault in [ElementFault::ClockRollbackRefresh,ElementFault::ClockNextDayRefresh]{
        let run=run_element(element_fixture(element_options(),7,None,NOW).await,ElementWorld::new(7),fault).await;
        assert_eq!(run.batch.unwrap().results[0].kind,Kind::Failed,"{fault:?}");assert!(run.trace.writes.is_empty(),"{fault:?}");
        assert!(element_rows(&run.source.join("diamond_spending.sqlite3")).is_empty());assert!(!run.trace.commands.contains(&11025));
    }
}
#[tokio::test]
async fn element_runtime_real_fallback_revalidation_state_change_never_becomes_fresh_authority(){
    let run=run_element(element_fixture(element_options(),7,None,NOW).await,ElementWorld::new(7),ElementFault::FallbackPreparedChanged).await;
    assert_eq!(run.batch.unwrap().results[0].kind,Kind::Failed);assert!(run.trace.writes.is_empty());
    assert!(element_rows(&run.source.join("diamond_spending.sqlite3")).is_empty());
    assert!(run.trace.commands.iter().filter(|command|**command==25000).count()>=2);
    assert_eq!(run.trace.commands.iter().filter(|command|**command==11000).count(),1);
}
#[tokio::test]
async fn element_runtime_original_python_post_roster_state_change_refuses_stale_stage(){
    let run=run_element(element_fixture(element_options(),7,None,NOW).await,ElementWorld::new(7),ElementFault::FinalStateChanged).await;
    assert_eq!(run.batch.unwrap().results[0].kind,Kind::Failed);assert!(run.trace.writes.is_empty());
    assert!(element_rows(&run.source.join("diamond_spending.sqlite3")).is_empty());
    assert!(run.trace.commands.contains(&11025));assert_eq!(run.trace.commands.iter().filter(|command|**command==11211).count(),5);
    assert_eq!(run.trace.commands.iter().filter(|command|**command==25000).count(),2);assert!(!run.trace.commands.contains(&11000));
}
