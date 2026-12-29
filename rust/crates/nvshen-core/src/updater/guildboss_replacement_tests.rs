use super::*;
use std::time::Duration;
use crate::transport::recruit_native_read::action::guildboss_native_journal_fixture as native_journal_directory;
#[tokio::test]
async fn guildboss_replacement_native_pending_blocks_actual_transaction_before_child_backup_or_swap(
) {
    let native = native_journal_directory(true).await;
    let (dir, target, folder, payload, update) = transaction_fixture();
    let db = native.path().join("legacy/diamond_spending.sqlite3");
    let store = crate::settings::Store::new(native.path().join("settings.protected"));
    let data = fs::read(&db).unwrap();
    let old = fs::read(&target).unwrap();
    let mut called = false;
    let result = apply::fixture_transaction_bound(&folder, &target, &update, &store, ||Ok(()), |_, _| {
        called = true;
        Ok(())
    });
    assert!(result.is_err());
    assert!(!called);
    assert_eq!(fs::read(&target).unwrap(), old);
    assert_eq!(fs::read(&db).unwrap(), data);
    assert_eq!(fs::read(folder.join("payload.exe")).unwrap(), payload);
    assert!(!folder.parent().unwrap().join("backups").exists());
}
#[tokio::test]
async fn guildboss_replacement_complete_native_record_and_original_bytes_survive_success_and_rollback(
) {
    for fail in [false, true] {
        let native = native_journal_directory(false).await;
        let (_dir, target, folder, _payload, update) = transaction_fixture();
        let db = native.path().join("legacy/diamond_spending.sqlite3");
        let store = crate::settings::Store::new(native.path().join("settings.protected"));
        let before = fs::read(&db).unwrap();
        let old = fs::read(&target).unwrap();
        let target_copy = target.clone();
        let locked_db = db.clone();
        let result = apply::fixture_transaction_bound(&folder, &target, &update, &store, ||Ok(()), move |path, _| {
            let contender = rusqlite::Connection::open(&locked_db).unwrap();
            contender.busy_timeout(Duration::ZERO).unwrap();
            assert!(contender.execute_batch("BEGIN IMMEDIATE").is_err(),"actual original B must stay locked across selfcheck and replacement");
            if fail && path == target_copy {
                Err("synthetic postcheck failure".into())
            } else {
                Ok(())
            }
        })
        .unwrap();
        assert_eq!(result.passed, !fail);
        assert_eq!(result.rolled_back, fail);
        assert_eq!(fs::read(&db).unwrap(), before);
        if fail {
            assert_eq!(fs::read(target).unwrap(), old);
        }
    }
}
#[tokio::test]
async fn guildboss_replacement_actual_data_pending_appears_after_parent_check_before_helper_and_blocks_before_child_backup_or_swap() {
    let complete = native_journal_directory(false).await;
    let pending = native_journal_directory(true).await;
    let store = crate::settings::Store::new(complete.path().join("settings.protected"));
    let db = complete.path().join("legacy/diamond_spending.sqlite3");
    let parent_guard = store.guildboss_replacement_guard().unwrap();
    parent_guard.recheck().unwrap();
    drop(parent_guard);
    let (_dir,target,folder,payload,update)=transaction_fixture();
    let old=fs::read(&target).unwrap();
    let actual_pending=fs::read(pending.path().join("legacy/diamond_spending.sqlite3")).unwrap();
    let expected=actual_pending.clone();
    let install_db=target.parent().unwrap().join("diamond_spending.sqlite3");
    let install_original=fs::read(&install_db).unwrap();
    let mut checks=0;
    let result=apply::fixture_transaction_bound(&folder,&target,&update,&store,||{
        // Simulates the actual B changing after normal parent shutdown checks
        // and protected source binding, before the helper's post-exit guard.
        fs::write(&db,&actual_pending).map_err(|e|e.to_string())
    },|_,_|{checks+=1;Ok(())});
    assert!(result.is_err());
    assert_eq!(checks,0);
    assert_eq!(fs::read(&db).unwrap(),expected);
    assert_eq!(fs::read(&install_db).unwrap(),install_original);
    assert_eq!(fs::read(&target).unwrap(),old);
    assert_eq!(fs::read(folder.join("payload.exe")).unwrap(),payload);
    assert!(!folder.parent().unwrap().join("backups").exists());
}
#[tokio::test]
async fn guildboss_replacement_physical_original_data_moved_or_replaced_after_parent_ticket_blocks_before_child_backup_or_swap() {
    for replace in [false,true] {
        let native=native_journal_directory(false).await;
        let store=crate::settings::Store::new(native.path().join("settings.protected"));
        let db=native.path().join("legacy/diamond_spending.sqlite3");
        let moved=native.path().join("legacy/moved-original.sqlite3");
        let business=fs::read(&db).unwrap();
        let parent_guard=store.guildboss_replacement_guard().unwrap();
        parent_guard.recheck().unwrap();drop(parent_guard);
        let (_dir,target,folder,payload,update)=transaction_fixture();
        let old=fs::read(&target).unwrap();let mut checks=0;
        let result=apply::fixture_transaction_bound(&folder,&target,&update,&store,||{
            fs::rename(&db,&moved).map_err(|e|e.to_string())?;
            if replace {
                let new_db=rusqlite::Connection::open(&db).map_err(|e|e.to_string())?;
                new_db.execute_batch("PRAGMA user_version=91").map_err(|e|e.to_string())?;
            }
            Ok(())
        },|_,_|{checks+=1;Ok(())});
        assert!(result.is_err());assert_eq!(checks,0);
        assert_eq!(fs::read(&moved).unwrap(),business);
        if replace {
            let c=rusqlite::Connection::open_with_flags(&db,rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
            assert_eq!(c.query_row("PRAGMA user_version",[],|r|r.get::<_,u32>(0)).unwrap(),91);
        }else{assert!(!db.exists());}
        assert_eq!(fs::read(&target).unwrap(),old);
        assert_eq!(fs::read(folder.join("payload.exe")).unwrap(),payload);
        assert!(!folder.parent().unwrap().join("backups").exists());
    }
}
#[test]
fn guildboss_replacement_bound_absent_actual_data_journal_stays_absent_through_transaction() {
    let data=tempfile::tempdir().unwrap();
    let source=data.path().join("legacy");fs::create_dir(&source).unwrap();
    fs::write(source.join("task_params.json"),b"{\"guildboss\":{\"want\":0}}").unwrap();
    let store=crate::settings::Store::new(data.path().join("settings.protected"));
    store.import_folder(None,&source).unwrap();
    let actual=source.join("diamond_spending.sqlite3");
    let (_dir,target,folder,_payload,update)=transaction_fixture();
    let receipt=apply::fixture_transaction_bound(&folder,&target,&update,&store,||Ok(()),|_,_|{
        assert!(!actual.exists());Ok(())
    }).unwrap();
    assert!(receipt.passed);
    assert!(!actual.exists());
}
#[test]
fn guildboss_replacement_bound_source_changed_after_ticket_refuses_before_child_or_backup() {
    let data=tempfile::tempdir().unwrap();
    let source=data.path().join("legacy");fs::create_dir(&source).unwrap();
    let config=source.join("task_params.json");
    fs::write(&config,b"{\"guildboss\":{\"want\":0}}").unwrap();
    let store=crate::settings::Store::new(data.path().join("settings.protected"));
    store.import_folder(None,&source).unwrap();
    let (_dir,target,folder,payload,update)=transaction_fixture();
    let old=fs::read(&target).unwrap();
    let mut checks=0;
    let result=apply::fixture_transaction_bound(&folder,&target,&update,&store,||{
        fs::write(&config,b"{\"guildboss\":{\"want\":1}}").map_err(|e|e.to_string())
    },|_,_|{checks+=1;Ok(())});
    assert!(result.is_err());assert_eq!(checks,0);
    assert_eq!(fs::read(&target).unwrap(),old);
    assert_eq!(fs::read(folder.join("payload.exe")).unwrap(),payload);
    assert!(!folder.parent().unwrap().join("backups").exists());
}
#[test]
fn guildboss_replacement_absence_stays_absent_and_appearance_or_bad_schema_refuses() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("diamond_spending.sqlite3");
    let guard = crate::economic::guildboss::replacement_guard(&path).unwrap();
    assert!(!path.exists());
    fs::write(&path, b"corrupt SQLite original").unwrap();
    assert!(guard.current().is_err());
    drop(guard);
    let original = fs::read(&path).unwrap();
    assert!(crate::economic::guildboss::replacement_guard(&path).is_err());
    assert_eq!(fs::read(path).unwrap(), original);
}
