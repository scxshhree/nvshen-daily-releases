use super::*;
use std::time::Duration;
use crate::transport::recruit_native_read::action::{guildboss_native_journal_fixture as boss_fixture,usegift_native_journal_fixture as gift_fixture};

fn copy_boss(source:&Path,target:&Path) {
    let from=rusqlite::Connection::open_with_flags(source,rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let sql:String=from.query_row("SELECT sql FROM sqlite_master WHERE name='guildboss_attempts_v1'",[],|row|row.get(0)).unwrap();
    let mut statement=from.prepare("SELECT id,identity,role_key,record_json FROM guildboss_attempts_v1 ORDER BY rowid").unwrap();
    let rows=statement.query_map([],|row|Ok((row.get::<_,String>(0)?,row.get::<_,String>(1)?,row.get::<_,String>(2)?,row.get::<_,String>(3)?))).unwrap().collect::<std::result::Result<Vec<_>,_>>().unwrap();
    let to=rusqlite::Connection::open(target).unwrap();to.execute_batch(&sql).unwrap();
    for row in rows {to.execute("INSERT INTO guildboss_attempts_v1 VALUES (?,?,?,?)",rusqlite::params![row.0,row.1,row.2,row.3]).unwrap();}
}
#[tokio::test]
async fn usegift_update_combo_actual_both_native_complete_records_survive_source_bound_success_and_rollback_on_one_locked_connection() {
    for rollback in [false,true] {
        let boss=Box::pin(boss_fixture(false)).await;let gift=Box::pin(gift_fixture(false)).await;
        let path=gift.path().join("legacy/diamond_spending.sqlite3");copy_boss(&boss.path().join("legacy/diamond_spending.sqlite3"),&path);
        let store=crate::settings::Store::new(gift.path().join("settings.protected"));let before=fs::read(&path).unwrap();
        let (_exe_root,target,folder,_payload,update)=transaction_fixture();let old=fs::read(&target).unwrap();let target_copy=target.clone();let held=path.clone();
        let result=apply::fixture_transaction_bound(&folder,&target,&update,&store,||Ok(()),move|exe,_| {
            let other=rusqlite::Connection::open(&held).unwrap();other.busy_timeout(Duration::ZERO).unwrap();assert!(other.execute_batch("BEGIN IMMEDIATE").is_err());
            if rollback&&exe==target_copy {Err("after-swap local verification refused".into())}else{Ok(())}
        }).unwrap();
        assert_eq!(result.passed,!rollback);assert_eq!(result.rolled_back,rollback);assert_eq!(fs::read(path).unwrap(),before);
        if rollback {assert_eq!(fs::read(target).unwrap(),old);}
    }
}
#[tokio::test]
async fn usegift_update_combo_pending_appearing_after_parent_capsule_stops_before_child_backup_or_swap_without_touching_other_database() {
    let old_gift=Box::pin(gift_fixture(false)).await;let pending=Box::pin(gift_fixture(true)).await;
    let store=crate::settings::Store::new(old_gift.path().join("settings.protected"));let path=old_gift.path().join("legacy/diamond_spending.sqlite3");
    let source=rusqlite::Connection::open_with_flags(pending.path().join("legacy/diamond_spending.sqlite3"),rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let native_json:String=source.query_row("SELECT record_json FROM usegift_attempts_v1 LIMIT 1",[],|row|row.get(0)).unwrap();
    let (_exe_root,target,folder,payload,update)=transaction_fixture();let old=fs::read(&target).unwrap();let a=target.parent().unwrap().join("diamond_spending.sqlite3");let original_a=fs::read(&a).unwrap();let mut checks=0;
    let result=apply::fixture_transaction_bound(&folder,&target,&update,&store,|| {
        let db=rusqlite::Connection::open(&path).map_err(|e|e.to_string())?;
        // The real native unknown record replaces only the terminal gift row;
        // all identity columns are also the exact unknown owner's originals.
        let row:serde_json::Value=serde_json::from_str(&native_json).map_err(|e|e.to_string())?;
        let role=crate::legacy_giftcode::role_digest(7,"ns_300")?;
        db.execute("DELETE FROM usegift_attempts_v1",[]).map_err(|e|e.to_string())?;
        db.execute("INSERT INTO usegift_attempts_v1 VALUES (?,?,?,?)",rusqlite::params![row["before"]["attempt"].as_str().unwrap(),row["before"]["identity"].as_str().unwrap(),role,native_json]).map_err(|e|e.to_string())?;
        Ok(())
    },|_,_|{checks+=1;Ok(())});
    assert!(result.is_err());assert_eq!(checks,0);assert_eq!(fs::read(a).unwrap(),original_a);assert_eq!(fs::read(target).unwrap(),old);assert_eq!(fs::read(folder.join("payload.exe")).unwrap(),payload);assert!(!folder.parent().unwrap().join("backups").exists());
}

fn absent_store_fixture()->(tempfile::TempDir,crate::settings::Store,PathBuf) {
    let root=tempfile::tempdir().unwrap();let source=root.path().join("legacy");fs::create_dir(&source).unwrap();
    fs::write(source.join("task_params.json"),b"{\"usegift\":{\"use\":false},\"guildboss\":{\"want\":0}}").unwrap();
    let store=crate::settings::Store::new(root.path().join("settings.protected"));store.import_folder(None,&source).unwrap();
    assert!(!source.join("diamond_spending.sqlite3").exists());(root,store,source)
}
fn sidecar235(path:&Path,target:&Path,kind:u8) {
    if kind==0 {fs::write(path,b"original orphan sidecar").unwrap();}
    else {
        let output=std::process::Command::new("cmd.exe").args(["/d","/c","mklink","/j"]).arg(path).arg(target).output().unwrap();
        assert!(output.status.success(),"temporary junction setup failed");
    }
}
fn remove_sidecar235(path:&Path,kind:u8) {if kind==0 {fs::remove_file(path).unwrap();}else{fs::remove_dir(path).unwrap();}}
#[test]
fn usegift_native_absent_shared_guard_existing_three_sidecars_and_dangling_links_refuse_before_child_backup_or_swap() {
    for suffix in ["-journal","-wal","-shm"] {for kind in [0u8,1,2] {
        let (data,store,source)=absent_store_fixture();let db=source.join("diamond_spending.sqlite3");
        let outside=data.path().join("outside");fs::create_dir(&outside).unwrap();let target=outside.join("destination");
        if kind==1 {fs::create_dir(&target).unwrap();fs::write(target.join("original.bin"),b"outside-original").unwrap();}
        let leaf=source.join(format!("diamond_spending.sqlite3{suffix}"));sidecar235(&leaf,&target,kind);
        assert!(store.guildboss_replacement_guard().is_err());
        let (_exe,target_exe,folder,payload,update)=transaction_fixture();let old=fs::read(&target_exe).unwrap();let protected=fs::read(data.path().join("settings.protected")).unwrap();let mut children=0;
        let result=apply::fixture_transaction_bound(&folder,&target_exe,&update,&store,||Ok(()),|_,_|{children+=1;Ok(())});
        assert!(result.is_err());assert_eq!(children,0);assert!(!db.exists());assert_eq!(fs::read(target_exe).unwrap(),old);assert_eq!(fs::read(folder.join("payload.exe")).unwrap(),payload);assert!(!folder.parent().unwrap().join("backups").exists());
        assert_eq!(fs::read(data.path().join("settings.protected")).unwrap(),protected);
        if kind==0 {assert_eq!(fs::read(&leaf).unwrap(),b"original orphan sidecar");}else if kind==1 {assert_eq!(fs::read(target.join("original.bin")).unwrap(),b"outside-original");}else{assert!(!target.exists());}
        remove_sidecar235(&leaf,kind);
    }}
}
#[test]
fn usegift_native_absent_shared_guard_sidecar_appearing_in_first_child_stops_before_second_child_backup_or_swap() {
    for suffix in ["-journal","-wal","-shm"] {for kind in [0u8,1,2] {
        let (data,store,source)=absent_store_fixture();let db=source.join("diamond_spending.sqlite3");
        let target=data.path().join("outside");if kind==1 {fs::create_dir(&target).unwrap();fs::write(target.join("original.bin"),b"outside-original").unwrap();}
        let leaf=source.join(format!("diamond_spending.sqlite3{suffix}"));
        let (_exe,target_exe,folder,payload,update)=transaction_fixture();let old=fs::read(&target_exe).unwrap();let protected=fs::read(data.path().join("settings.protected")).unwrap();let mut children=0;
        let result=apply::fixture_transaction_bound(&folder,&target_exe,&update,&store,||Ok(()),|_,_| {
            children+=1;assert_eq!(children,1,"a stale missing-DB guard must not reach another child");sidecar235(&leaf,&target,kind);Ok(())
        });
        assert!(result.is_err());assert_eq!(children,1);assert!(!db.exists());assert_eq!(fs::read(target_exe).unwrap(),old);assert_eq!(fs::read(folder.join("payload.exe")).unwrap(),payload);assert!(!folder.parent().unwrap().join("backups").exists());
        assert_eq!(fs::read(data.path().join("settings.protected")).unwrap(),protected);
        if kind==0 {assert_eq!(fs::read(&leaf).unwrap(),b"original orphan sidecar");}else if kind==1 {assert_eq!(fs::read(target.join("original.bin")).unwrap(),b"outside-original");}else{assert!(!target.exists());}
        remove_sidecar235(&leaf,kind);
    }}
}
#[tokio::test]
async fn usegift_native_present_wal_two_table_replay_keeps_normal_sidecars_and_one_write_lock_through_bound_update() {
    let boss=Box::pin(boss_fixture(false)).await;let gift=Box::pin(gift_fixture(false)).await;
    let db=gift.path().join("legacy/diamond_spending.sqlite3");copy_boss(&boss.path().join("legacy/diamond_spending.sqlite3"),&db);
    let writer=rusqlite::Connection::open(&db).unwrap();writer.execute_batch("PRAGMA journal_mode=WAL").unwrap();
    assert_eq!(writer.query_row::<String,_,_>("PRAGMA journal_mode",[],|row|row.get(0)).unwrap(),"wal");
    writer.query_row::<u32,_,_>("SELECT COUNT(*) FROM usegift_attempts_v1",[],|row|row.get(0)).unwrap();let original=fs::read(&db).unwrap();
    let store=crate::settings::Store::new(gift.path().join("settings.protected"));let (_exe,target,folder,_payload,update)=transaction_fixture();let mut children=0;
    let receipt=apply::fixture_transaction_bound(&folder,&target,&update,&store,||Ok(()),|_,_| {
        children+=1;let other=rusqlite::Connection::open(&db).unwrap();other.busy_timeout(Duration::ZERO).unwrap();assert!(other.execute_batch("BEGIN IMMEDIATE").is_err());
        assert!(db.with_extension("sqlite3-wal").exists());assert!(db.with_extension("sqlite3-shm").exists());Ok(())
    }).unwrap();
    assert!(receipt.passed);assert_eq!(children,2);assert_eq!(fs::read(&db).unwrap(),original);drop(writer);
}
