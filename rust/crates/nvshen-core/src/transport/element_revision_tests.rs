//! Real original service/socket regressions. UNCOMPILED/UNRUN.
use super::*;

#[tokio::test]
async fn element_revision_complete_absent_primary_uses_original_backup_and_exact_raw_reads(){
    let run=run_element(element_fixture(element_options(),7,None,NOW).await,ElementWorld::new(7),ElementFault::PrimarySilent).await;
    let batch=run.batch.unwrap();assert_eq!(batch.results[0].kind,Kind::Completed);assert_eq!(batch.results[0].done,1);
    assert_eq!(run.trace.commands.iter().filter(|command|**command==11000).count(),2);
    assert_eq!(run.trace.writes.len(),1);assert_eq!(run.trace.writes[0].0,25001);
    let row=element_rows(&run.source.join("diamond_spending.sqlite3")).remove(0);
    let reads:Vec<crate::element::Read>=serde_json::from_value(row["before"]["reads"].clone()).unwrap();
    assert_eq!(reads.len(),17);assert_eq!(reads[6].command,11025);assert_eq!(reads[6].floor,reads[6].through);
    assert_eq!(reads[7].command,1199);assert_eq!(reads[8].command,11000);
    assert!(!reads[6].wire.is_empty());assert!(!reads[8].wire.is_empty());
    let packets=row["before"]["native"].as_array().unwrap().iter().map(|raw|Packet {
        sequence:raw["sequence"].as_u64().unwrap(),command:raw["command"].as_u64().unwrap()as u16,
        body:serde_json::from_value::<Vec<u8>>(raw["body"].clone()).unwrap().into(),tail:Vec::new().into(),data:Some(raw["data"].clone()),
    }).collect::<Vec<_>>();
    let role=crate::login::gateway::Role{rid:7,server_id:"ns_300".into(),name:"Fixture".into(),level:80};
    let observed=crate::element::native_snapshot(Codec::bundled().unwrap(),&role,&packets,&reads).unwrap();
    assert_eq!(serde_json::to_value(&observed.0).unwrap(),row["before"]["snapshot"]);
    let mut changed=reads.clone();changed[6].wire.clear();assert!(crate::element::native_snapshot(Codec::bundled().unwrap(),&role,&packets,&changed).is_err());
    let mut changed=reads.clone();changed.remove(6);assert!(crate::element::native_snapshot(Codec::bundled().unwrap(),&role,&packets,&changed).is_err());
    let mut changed=reads.clone();changed[8].command=11025;assert!(crate::element::native_snapshot(Codec::bundled().unwrap(),&role,&packets,&changed).is_err());
    let mut changed=packets.clone();let backup=changed.iter_mut().find(|packet|packet.command==11000).unwrap();backup.body=vec![0].into();
    assert!(crate::element::native_snapshot(Codec::bundled().unwrap(),&role,&changed,&reads).is_err());
}

#[tokio::test]
async fn element_revision_valid_empty_primary_never_falls_back_to_another_roster(){
    let run=run_element(element_fixture(element_options(),7,None,NOW).await,ElementWorld::new(7),ElementFault::InsufficientCamp).await;
    assert_eq!(run.batch.unwrap().results[0].kind,Kind::Failed);assert!(run.trace.writes.is_empty());
    assert!(!run.trace.commands.contains(&11000));assert!(element_rows(&run.source.join("diamond_spending.sqlite3")).is_empty());
}

#[tokio::test]
async fn element_revision_partial_primary_closes_without_backup_or_attempt(){
    let run=run_element(element_fixture(element_options(),7,None,NOW).await,ElementWorld::new(7),ElementFault::PrimaryPartial).await;
    assert_eq!(run.batch.unwrap().results[0].kind,Kind::Failed);assert!(run.trace.writes.is_empty());
    assert!(!run.trace.commands.contains(&11000));assert!(element_rows(&run.source.join("diamond_spending.sqlite3")).is_empty());
}

#[tokio::test]
async fn element_revision_malformed_primary_closes_without_backup_or_attempt(){
    let run=run_element(element_fixture(element_options(),7,None,NOW).await,ElementWorld::new(7),ElementFault::PrimaryMalformed).await;
    assert_eq!(run.batch.unwrap().results[0].kind,Kind::Failed);assert!(run.trace.writes.is_empty());
    assert!(!run.trace.commands.contains(&11000));assert!(element_rows(&run.source.join("diamond_spending.sqlite3")).is_empty());
}

#[tokio::test]
async fn element_revision_disconnected_primary_never_reuses_socket_for_backup(){
    let run=run_element(element_fixture(element_options(),7,None,NOW).await,ElementWorld::new(7),ElementFault::PrimaryEof).await;
    assert_eq!(run.batch.unwrap().results[0].kind,Kind::Failed);assert!(run.trace.writes.is_empty());
    assert!(!run.trace.commands.contains(&11000));assert!(element_rows(&run.source.join("diamond_spending.sqlite3")).is_empty());
}

#[tokio::test]
async fn element_revision_primary_cancel_never_creates_backup_window(){
    crate::transport::element_native::set_test_hook("primary-roster-sent",Box::new(|cancel|cancel.cancel()));
    let run=run_element(element_fixture(element_options(),7,None,NOW).await,ElementWorld::new(7),ElementFault::PrimarySilent).await;
    assert_eq!(run.batch.unwrap().results[0].kind,Kind::Failed);assert!(run.trace.writes.is_empty());
    assert!(!run.trace.commands.contains(&11000));assert!(element_rows(&run.source.join("diamond_spending.sqlite3")).is_empty());
}

#[tokio::test]
async fn element_revision_late_partial_primary_tail_cannot_enter_backup_window(){
    let run=run_element(element_fixture(element_options(),7,None,NOW).await,ElementWorld::new(7),ElementFault::PrimaryLateTail).await;
    assert_eq!(run.batch.unwrap().results[0].kind,Kind::Failed);assert!(run.trace.writes.is_empty());
    assert!(!run.trace.commands.contains(&11000));assert!(element_rows(&run.source.join("diamond_spending.sqlite3")).is_empty());
}
