//! Protected-only settings use the actual protected parent, never an imported directory.
use super::*;

async fn protected_fixture(route:Route)->Fixture {
    let root=tempfile::tempdir().unwrap();let settings=Store::new(root.path().join("settings.protected"));
    let snapshot=settings.snapshot().unwrap();settings.save_task(snapshot.revision.as_deref(),"recruit",route.options()).unwrap();
    save_care(&settings,if route==Route::Paid {440}else{0});
    let accounts_dir=root.path().join("accounts");fs::create_dir(&accounts_dir).unwrap();
    let accounts=accounts_dir.join("accounts.protected");let store=AccountStore::new(accounts.clone());
    let mut account=NewAccount::temporary("recruit71".into(),"synthetic-password".into(),Channel::Gjx);
    account.binding=Some(Binding {rid:7,server_id:"ns_300".into(),name:"Fixture".into()});store.add(None,account).unwrap();
    // Fixture.source is only the journal-root test locator here, not saved source custody.
    let journal_root=root.path().to_owned();Fixture::bind(root,journal_root,accounts,settings,Purpose::Manual).await
}

#[tokio::test]
async fn recruit127_actual_protected_only_free_and_items_keep_original_store_without_imported_legacy_directory() {
    for route in [Route::Free,Route::HighTicket,Route::NormalLastTicket,Route::Friendship] {
        let mut fixture=protected_fixture(route).await;let installed=install(&mut fixture,PlanKind::Protected);
        let run=fixture.run(route,Fault::None,None).await;assert_complete(&run,route,0);
        assert_eq!(fixture.journal(),fixture.root.path().join("diamond_spending.sqlite3"));
        assert_eq!(installed.record.lock().unwrap().protected_journal.as_ref(),Some(&fixture.journal()));
        assert!(!fixture.root.path().join("legacy").exists());assert!(!fixture.root.path().join("task_params.json").exists());
        assert!(!fixture.root.path().join("unattended.lock").exists());
        let before:Value=serde_json::from_str(&run.rows[0].before).unwrap();
        assert!(before["source"]["selection"]["source"].is_null());
        assert_eq!(before["source"]["selection"]["settingsPath"],json!(fixture.root.path().join("settings.protected")));
        assert!(run.entries.is_empty());
    }
}

#[tokio::test]
async fn recruit127_actual_protected_only_explicit_gui_policy_paid220_keeps_real_source_and_no_legacy_lock() {
    let mut fixture=protected_fixture(Route::Paid).await;let installed=install(&mut fixture,PlanKind::Protected);
    let run=fixture.run(Route::Paid,Fault::None,None).await;assert_complete(&run,Route::Paid,0);
    assert_eq!(installed.record.lock().unwrap().protected_journal.as_ref(),Some(&fixture.journal()));
    let before:Value=serde_json::from_str(&run.rows[0].before).unwrap();
    assert!(before["source"]["selection"]["source"].is_null());assert_eq!(before["policy"]["kind"],"ExplicitGuiSave");
    assert_eq!(before["amount"],220);assert_eq!(run.trace.entries_at_wire[0].reserved,220);
    assert!(!fixture.root.path().join("legacy").exists());assert!(!fixture.root.path().join("unattended.lock").exists());
}

#[tokio::test]
async fn recruit127_actual_protected_only_same_byte_protected_replacement_refuses_original_admission_before_wire() {
    let mut fixture=protected_fixture(Route::Paid).await;let original=fixture.authority.queued_original().await;
    let protected=fixture.root.path().join("settings.protected");equal_replace(&protected);
    let run=fixture.run(Route::Paid,Fault::None,Some(original)).await;
    assert_eq!(run.result.as_ref().err().unwrap().outcome,Outcome::NotSent);
    assert!(run.trace.requests.is_empty());assert!(run.rows.is_empty());assert!(run.entries.is_empty());
    assert!(protected.with_extension("recruit111-original").exists());assert!(!fixture.root.path().join("legacy").exists());
}
