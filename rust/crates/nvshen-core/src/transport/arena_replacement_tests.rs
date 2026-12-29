//! Actual native battle/control histories reach the original replacement owners.
use super::*;

fn assert_original_replacement_fenced(run:&ArenaRun235,expected:crate::economic::Error){
    let path=run.source.join("diamond_spending.sqlite3");let bytes=fs::read(&path).unwrap();
    let db=Connection::open_with_flags(&path,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    assert_eq!(crate::economic::arena235::check_replacement_clear(&db),Err(expected));drop(db);
    assert!(run.settings.guildboss_replacement_guard().is_err());
    assert!(crate::economic::usegift::SourceSwitchGuard::capture(&run.source).is_err());
    assert_eq!(fs::read(&path).unwrap(),bytes);
}

#[tokio::test]
async fn arena_replacement_actual_unknown_battle_blocks_original_update_and_source_switch_without_debit(){
    let run=run235(fixture235(options235(1)).await,ArenaWorld235::new(1),ArenaFault235::CancelAck).await;
    assert!(run.report.as_ref().unwrap().pending);assert_eq!(run.trace.draws.len(),1);
    assert_eq!(states235(&run.source.join("diamond_spending.sqlite3")).len(),1);
    assert_original_replacement_fenced(&run,crate::economic::Error::Pending);
}

#[tokio::test]
async fn arena_replacement_actual_unknown_purchase_blocks_both_original_owners_and_preserves_reserved_diamonds(){
    let mut options=options235(1);options["max_buy"]=json!(1);
    let mut world=ArenaWorld235::new(1);world.free=0;world.full_absence=true;
    let run=run235(funded_fixture_completion(options,100).await,world,ArenaFault235::ControlCancelCompletion).await;
    assert!(run.report.as_ref().unwrap().pending);assert!(run.trace.draws.is_empty());
    assert_eq!(run.trace.commands.iter().filter(|command|**command==20207).count(),1);
    let rows=control_rows_completion(&run.source.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),1);assert_ne!(rows[0]["state"],"complete");
    assert_original_replacement_fenced(&run,crate::economic::Error::Pending);
}

#[tokio::test]
async fn arena_replacement_actual_unknown_refresh_without_spending_entry_keeps_confirmed_battle_and_blocks_both_owners(){
    let mut world=ArenaWorld235::new(1);world.refresh_fixture=true;
    let run=run235(fixture235(options235(2)).await,world,ArenaFault235::RefreshNoChangeCompletion).await;
    assert!(run.report.as_ref().unwrap().pending);assert_eq!(run.report.as_ref().unwrap().settled,1);
    assert_eq!(run.trace.commands.iter().filter(|command|**command==20206).count(),1);
    let path=run.source.join("diamond_spending.sqlite3");let rows=control_rows_completion(&path);assert_eq!(rows.len(),1);assert_ne!(rows[0]["state"],"complete");
    let db=Connection::open_with_flags(&path,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    assert_eq!(db.query_row::<u32,_,_>("SELECT COUNT(*) FROM entries",[],|row|row.get(0)).unwrap(),0);drop(db);
    assert_original_replacement_fenced(&run,crate::economic::Error::Pending);
}

async fn replacement_clear_fixture(options:Value)->Fixture{
    let root=tempfile::tempdir().unwrap();let source=root.path().join("legacy");fs::create_dir(&source).unwrap();
    // A successful whole-source replacement requires the lock to belong to
    // the imported namespace; late unowned lock appearance must still refuse.
    fs::write(source.join("unattended.lock"),b"").unwrap();
    fs::write(source.join("task_params.json"),serde_json::to_vec(&json!({"arena":options})).unwrap()).unwrap();
    let settings=Store::new(root.path().join("settings.protected"));let saved=settings.import_folder(None,&source).unwrap();
    let mut care=saved.care;care["spending"]["reserve"]=json!(0);care["spending"]["day_limit"]=json!(1000);care["spending"]["categories"]["other"]=json!(100);
    settings.save_care(saved.revision.as_deref(),None,care).unwrap();
    let directory=root.path().join("accounts");fs::create_dir(&directory).unwrap();let accounts=directory.join("accounts.protected");
    let store=AccountStore::new(accounts.clone());let mut row=NewAccount::temporary("recruit71".into(),"synthetic-password".into(),Channel::Gjx);
    row.binding=Some(Binding{rid:7,server_id:"ns_300".into(),name:"Fixture".into()});store.add(None,row).unwrap();
    Fixture::bind(root,source,accounts,settings,Purpose::Manual).await
}

#[tokio::test]
async fn arena_replacement_actual_completed_purchase_and_battle_allow_same_original_owners_without_record_changes(){
    let mut options=options235(1);options["max_buy"]=json!(1);
    let mut world=ArenaWorld235::new(1);world.free=0;world.full_absence=true;
    let run=run235(replacement_clear_fixture(options).await,world,ArenaFault235::None).await;
    assert!(!run.report.as_ref().unwrap().pending);assert_eq!(run.report.as_ref().unwrap().bought,1);assert_eq!(run.report.as_ref().unwrap().settled,1);
    let path=run.source.join("diamond_spending.sqlite3");let bytes=fs::read(&path).unwrap();
    let db=Connection::open_with_flags(&path,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    crate::economic::arena235::check_replacement_clear(&db).unwrap();drop(db);
    let update=run.settings.guildboss_replacement_guard().unwrap();update.recheck().unwrap();drop(update);
    let switch=crate::economic::usegift::SourceSwitchGuard::capture(&run.source).unwrap();switch.check().unwrap();drop(switch);
    assert_eq!(fs::read(&path).unwrap(),bytes);
}

#[tokio::test]
async fn arena_replacement_actual_corrupt_completed_control_is_rejected_before_either_original_owner_can_replace(){
    let mut options=options235(1);options["max_buy"]=json!(1);
    let mut world=ArenaWorld235::new(1);world.free=0;world.full_absence=true;
    let run=run235(funded_fixture_completion(options,100).await,world,ArenaFault235::None).await;
    assert!(!run.report.as_ref().unwrap().pending);let path=run.source.join("diamond_spending.sqlite3");
    let mut row=control_rows_completion(&path).remove(0);row["known"]["facts"]["grossGoldDebit"]=json!(0);
    let db=Connection::open(&path).unwrap();assert_eq!(db.execute("UPDATE arena_controls_v1 SET record_json=?",[serde_json::to_string(&row).unwrap()]).unwrap(),1);drop(db);
    assert_original_replacement_fenced(&run,crate::economic::Error::Storage);
}
