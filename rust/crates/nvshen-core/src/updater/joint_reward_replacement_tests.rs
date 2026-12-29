use super::*;
#[tokio::test]
async fn joint_dispatch_and_idle_native_unknowns_refuse_actual_updater_before_backup_or_swap(){
    for idle in[false,true]{
        let donor=Box::pin(crate::transport::dispatch_actor_read::joint_unknown_replacement_fixture(idle)).await;
        let store=crate::settings::Store::new(donor.path().join("settings.protected"));let journal=donor.path().join("free-rewards-v1.sqlite3");let receipt=fs::read(&journal).unwrap();let protected=fs::read(donor.path().join("settings.protected")).unwrap();
        let(_root,target,folder,payload,update)=transaction_fixture();let old=fs::read(&target).unwrap();let mut called=false;
        let result=apply::fixture_transaction_bound(&folder,&target,&update,&store,||Ok(()),|_,_|{called=true;Ok(())});assert!(result.is_err());assert!(!called);assert_eq!(fs::read(&target).unwrap(),old);assert_eq!(fs::read(folder.join("payload.exe")).unwrap(),payload);assert!(!folder.parent().unwrap().join("backups").exists());assert_eq!(fs::read(&journal).unwrap(),receipt);assert_eq!(fs::read(donor.path().join("settings.protected")).unwrap(),protected);
    }
}
#[test]
fn joint_reward_journal_identity_replacement_between_parent_capsule_and_child_refuses_without_swap(){
    let data=tempfile::tempdir().unwrap();let source=data.path().join("legacy");fs::create_dir(&source).unwrap();fs::write(source.join("task_params.json"),b"{\"guildboss\":{\"want\":0}}").unwrap();let store=crate::settings::Store::new(data.path().join("settings.protected"));store.import_folder(None,&source).unwrap();
    let journal=data.path().join("free-rewards-v1.sqlite3");let original=crate::receipts::Journal::new(&journal);let mut permit=original.reserve(&"a".repeat(64),crate::receipts::FreeAction::DailyGift,"old",1793621880,&serde_json::json!({"status":0})).unwrap();permit.cancel_unsent().unwrap();drop(permit);let bytes=fs::read(&journal).unwrap();
    let(_root,target,folder,payload,update)=transaction_fixture();let old=fs::read(&target).unwrap();let mut called=false;
    let result=apply::fixture_transaction_bound(&folder,&target,&update,&store,||{let retained=journal.with_extension("original-retained");fs::rename(&journal,&retained).map_err(|e|e.to_string())?;fs::write(&journal,&bytes).map_err(|e|e.to_string())?;Ok(())},|_,_|{called=true;Ok(())});
    assert!(result.is_err());assert!(!called);assert_eq!(fs::read(&target).unwrap(),old);assert_eq!(fs::read(folder.join("payload.exe")).unwrap(),payload);assert!(!folder.parent().unwrap().join("backups").exists());assert_eq!(fs::read(journal).unwrap(),bytes);
}

#[tokio::test]
async fn idle_confirm_wait_cycle_and_before_unknowns_block_actual_updater_without_replay_or_swap(){
    for standalone in [false,true]{for before_raw in [false,true]{
        let donor=Box::pin(crate::transport::dispatch_actor_read::idle_confirm_wait_replacement_fixture(standalone,before_raw)).await;
        let store=crate::settings::Store::new(donor.path().join("settings.protected"));
        let journal=donor.path().join("free-rewards-v1.sqlite3");let receipts=fs::read(&journal).unwrap();
        let protected=fs::read(donor.path().join("settings.protected")).unwrap();
        let(_root,target,folder,payload,update)=transaction_fixture();let old=fs::read(&target).unwrap();let mut called=false;
        let result=apply::fixture_transaction_bound(&folder,&target,&update,&store,||Ok(()),|_,_|{called=true;Ok(())});
        assert!(result.is_err());assert!(!called);assert_eq!(fs::read(&target).unwrap(),old);
        assert_eq!(fs::read(folder.join("payload.exe")).unwrap(),payload);
        assert!(!folder.parent().unwrap().join("backups").exists());
        assert_eq!(fs::read(&journal).unwrap(),receipts);
        assert_eq!(fs::read(donor.path().join("settings.protected")).unwrap(),protected);
        let db=rusqlite::Connection::open(&journal).unwrap();
        let original=crate::receipts::idle_confirm_wait_fixture::row(&db,None).unwrap();
        assert_eq!(original.state,"attempted");assert!(original.after.is_none());
    }}
}
