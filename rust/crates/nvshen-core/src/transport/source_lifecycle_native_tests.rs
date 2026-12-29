//! UNCOMPILED/UNRUN. Real original Codec/TCP/SQLite/Actors; no DTO settlement.
use super::*;

async fn missing_source(options:Value,rid:u32)->(tempfile::TempDir,Fixture) {
    let root=tempfile::tempdir().unwrap();let source=root.path().join("legacy");fs::create_dir(&source).unwrap();
    fs::write(source.join("task_params.json"),serde_json::to_vec(&json!({"arena":options235(0),"sweep":options})).unwrap()).unwrap();
    assert!(!source.join("unattended.lock").exists());let fixture=sweep_fixture_source(Value::Null,rid,Some(source),NOW).await;(root,fixture)
}
async fn prepared_sweep(fixture:Fixture,mut world:World,fault:Fault)->Run {
    let _catalog=crate::tasks::recruit_entry180_fixture::SweepEntry::enter();
    let Fixture {root,source,accounts,settings,authority,actor,peer,native_started}=fixture;
    let (service,execution,http)=authority.arena315_into_service().await;http.repeat_first_pending_for_fixture(1);let mut peer=peer.unwrap();let rid=world.rid;
    let queued=async {let result=service.run_prepared_tasks(vec!["sweep".into()],7,rid,"ns_300".into(),execution).await;service.disconnect().await;result};
    let(batch,(),trace)=tokio::join!(queued,actor.unwrap().run(),sweep_peer(&mut peer,&mut world,fault,native_started,&source));
    eprintln!("[source-prepared-diagnostic] batch={batch:?}; HTTP={:?}",http.completed());
    assert_eq!(http.completed().0,0);Run {batch,trace,fixture:(root,source,accounts,settings)}
}

#[tokio::test]
async fn source_lifecycle_prepared_real_absent_to_created_one_native_settlement_then_source_switch_and_update() {
    let(_source,fixture)=missing_source(sweep_options(1),7).await;let settings_before=fs::read(fixture.root.path().join("settings.protected")).unwrap();let source_before=fs::read(fixture.source.join("task_params.json")).unwrap();
    let run=prepared_sweep(fixture,World::new(7),Fault::None).await;let batch=run.batch.unwrap();assert_eq!(batch.results[0].kind,Kind::Completed);assert_eq!(batch.results[0].done,1);assert_eq!(run.trace.writes.len(),1);
    assert!(run.fixture.1.join("unattended.lock").is_file());let rows=sweep_rows(&run.fixture.1.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),1);assert_eq!(rows[0]["state"],"complete");
    assert!(serde_json::from_slice::<Value>(&fs::read(receipt_path(&run.fixture.1,7)).unwrap()).unwrap()["pending"].is_null());
    assert_eq!(fs::read(run.fixture.0.path().join("settings.protected")).unwrap(),settings_before);assert_eq!(fs::read(run.fixture.1.join("task_params.json")).unwrap(),source_before);
    let guard=run.fixture.3.guildboss_replacement_guard().unwrap();guard.recheck().unwrap();drop(guard);
    let saved=run.fixture.3.snapshot().unwrap();let target=run.fixture.0.path().join("target");fs::create_dir(&target).unwrap();fs::write(target.join("task_params.json"),b"{}").unwrap();
    assert!(run.fixture.3.source_initialization_strict_previous_for_test(saved.revision.as_deref()).is_err());
    assert!(run.fixture.3.import_folder(saved.revision.as_deref(),&target).is_ok());assert_eq!(sweep_rows(&run.fixture.1.join("diamond_spending.sqlite3")),rows);
}

#[tokio::test]
async fn source_lifecycle_prepared_unknown_stays_same_attempt_across_stop_alias_and_new_day() {
    let(_source,fixture)=missing_source(sweep_options(1),7).await;
    let run=prepared_sweep(fixture,World::new(7),Fault::MissingAck).await;let batch=run.batch.unwrap();assert_eq!(batch.results[0].kind,Kind::Pending);assert_eq!(batch.results[0].done,0);assert_eq!(run.trace.writes.len(),1);
    let path=run.fixture.1.join("diamond_spending.sqlite3");let original=sweep_rows(&path);let receipt=fs::read(receipt_path(&run.fixture.1,7)).unwrap();
    assert!(run.fixture.3.guildboss_replacement_guard().is_err());let saved=run.fixture.3.snapshot().unwrap();let other=run.fixture.0.path().join("other");fs::create_dir(&other).unwrap();fs::write(other.join("task_params.json"),b"{}").unwrap();assert!(run.fixture.3.import_folder(saved.revision.as_deref(),&other).is_err());
    let fixture=sweep_fixture_source(sweep_options(1),7,Some(run.fixture.1.clone()),NOW+86400).await;let mut world=World::new(7);world.now+=86400;
    let retry=prepared_sweep(fixture,world,Fault::None).await;assert_eq!(retry.batch.unwrap().results[0].kind,Kind::Pending);assert!(retry.trace.writes.is_empty());assert!(!retry.trace.commands.contains(&13000));assert_eq!(sweep_rows(&path),original);assert_eq!(fs::read(receipt_path(&run.fixture.1,7)).unwrap(),receipt);
}

#[tokio::test]
async fn source_lifecycle_prepared_different_role_same_db_preserves_other_unknown_without_creation_replay() {
    let(_source,fixture)=missing_source(sweep_options(1),7).await;
    let blocked=prepared_sweep(fixture,World::new(7),Fault::MissingAck).await;assert_eq!(blocked.batch.unwrap().results[0].kind,Kind::Pending);let path=blocked.fixture.1.join("diamond_spending.sqlite3");let before=sweep_rows(&path);
    let fixture=sweep_fixture_source(sweep_options(1),9,Some(blocked.fixture.1.clone()),NOW).await;
    let run=prepared_sweep(fixture,World::new(9),Fault::None).await;assert_eq!(run.batch.unwrap().results[0].done,1);assert_eq!(run.trace.writes.len(),1);
    let after=sweep_rows(&path);assert_eq!(after.len(),2);assert_eq!(after[0],before[0]);assert_eq!(after[1]["state"],"complete");assert!(run.fixture.3.guildboss_replacement_guard().is_err());
}

#[tokio::test]
async fn source_lifecycle_prepared_preview_and_zero_keep_absent_source_and_all_transaction_files_absent() {
    for options in [json!({"times":0,"dry_run":false}),json!({"times":1,"dry_run":true})] {
        let(_source,fixture)=missing_source(options,7).await;let run=prepared_sweep(fixture,World::new(7),Fault::None).await;
        assert_eq!(run.batch.unwrap().results[0].done,0);assert!(run.trace.writes.is_empty());assert!(!run.fixture.1.join("unattended.lock").exists());assert!(!run.fixture.1.join("diamond_spending.sqlite3").exists());assert!(!run.fixture.1.join("story_sweep_receipts").exists());
    }
}

#[tokio::test]
async fn source_lifecycle_prepared_batch_uses_same_selected_source_and_original_cleanup() {
    let(_source,fixture)=missing_source(sweep_options(1),7).await;let settings=fs::read(fixture.root.path().join("settings.protected")).unwrap();
    let(state,trace,(_root,source,store))=selected_batch(fixture,World::new(7),Fault::None).await;
    eprintln!("[source-batch-diagnostic] detail={}; results={:?}",state.rows[0].detail,state.rows[0].results);
    assert_eq!(state.rows[0].status,crate::batch::Status::Completed);assert_eq!(state.rows[0].results[0].done,1);assert_eq!(trace.writes.len(),1);assert!(!state.active&&!state.holds_sessions);assert!(state.cleanup_error.is_none());
    assert_eq!(fs::read(_root.path().join("settings.protected")).unwrap(),settings);assert!(source.join("unattended.lock").exists());let guard=store.guildboss_replacement_guard().unwrap();guard.recheck().unwrap();
}

#[tokio::test]
async fn source_lifecycle_prepared_legacy_unknown_never_gains_sender_from_created_provenance() {
    let(_source,fixture)=missing_source(sweep_options(1),7).await;let mut pending=old_pending();pending["origin"]=json!("importedUnknown");pending["evidence"]=json!({"old":"a".repeat(64)});legacy_receipt(&fixture.source,7,pending);
    let bytes=fs::read(receipt_path(&fixture.source,7)).unwrap();let run=prepared_sweep(fixture,World::new(7),Fault::None).await;
    assert_eq!(run.batch.unwrap().results[0].kind,Kind::Pending);assert!(run.trace.writes.is_empty());assert!(!run.trace.commands.contains(&13000));assert_eq!(fs::read(receipt_path(&run.fixture.1,7)).unwrap(),bytes);assert!(!run.fixture.1.join("diamond_spending.sqlite3").exists());
}
