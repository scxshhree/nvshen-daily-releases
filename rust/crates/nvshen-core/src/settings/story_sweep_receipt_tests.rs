//! Real temporary files and physical identities; definitions authored UNRUN.
use super::*;
fn source()->tempfile::TempDir {tempfile::tempdir().unwrap()}
fn receipt(root:&Path,rid:u32,pending:Value)->PathBuf {
    let folder=root.join("story_sweep_receipts");fs::create_dir_all(&folder).unwrap();let path=folder.join(format!("{}.json",crate::legacy_giftcode::role_digest(rid,"ns_300").unwrap()));
    fs::write(&path,serde_json::to_vec(&json!({"version":1,"role":[rid,"ns_300"],"pending":pending})).unwrap()).unwrap();path
}
fn pending_value()->Value {json!({"day":1,"dun_id":10020,"num":1,"auto_num":0,"stage_auto_num":0,"origin":"reservedBeforeSend","evidence":{}})}
fn replace(path:&Path) {let raw=fs::read(path).unwrap();let retained=path.parent().unwrap().parent().unwrap().join(format!("story-retained-{}",uuid::Uuid::new_v4().simple()));fs::rename(path,retained).unwrap();fs::write(path,raw).unwrap();}
#[test]
fn story_receipt_preview_keeps_missing_source_root_missing_and_original_pending_bytes_unchanged() {
    let root=source();let captured=LegacyStoryReceipt::capture(root.path(),7,"ns_300",true).unwrap();captured.current().unwrap();assert!(!captured.pending());assert!(!root.path().join("story_sweep_receipts").exists());drop(captured);
    let path=receipt(root.path(),7,pending_value());let raw=fs::read(&path).unwrap();let preview=LegacyStoryReceipt::capture(root.path(),7,"ns_300",true).unwrap();assert!(preview.pending());preview.current().unwrap();drop(preview);assert_eq!(fs::read(&path).unwrap(),raw);assert!(!path.with_extension("lock").exists());
}
#[test]
fn story_receipt_pending_origin_and_evidence_and_integer_shapes_are_exact() {
    let root=source();let mut imported=pending_value();imported["origin"]=json!("importedUnknown");imported["evidence"]=json!({"origin":"a".repeat(64)});let path=receipt(root.path(),7,imported.clone());assert!(LegacyStoryReceipt::capture(root.path(),7,"ns_300",true).unwrap().pending());
    for case in 0..7 {let mut changed=imported.clone();match case {0=>changed["num"]=json!(2),1=>changed["day"]=json!(true),2=>changed["origin"]=json!("reservedBeforeSend"),3=>changed["evidence"]=json!({}),4=>changed["evidence"]=json!({"raw":"A".repeat(64)}),5=>changed["future"]=json!(1),_=>changed["dun_id"]=json!(0)}
        fs::write(&path,serde_json::to_vec(&json!({"version":1,"role":[7,"ns_300"],"pending":changed})).unwrap()).unwrap();assert!(LegacyStoryReceipt::capture(root.path(),7,"ns_300",true).is_err(),"{case}");}
}
#[test]
fn story_receipt_duplicate_fields_filename_role_or_version_mismatch_are_never_adopted() {
    let root=source();let path=receipt(root.path(),7,Value::Null);
    for raw in [r#"{"version":1,"version":1,"role":[7,"ns_300"],"pending":null}"#,r#"{"version":2,"role":[7,"ns_300"],"pending":null}"#,r#"{"version":1,"role":[8,"ns_300"],"pending":null}"#] {
        fs::write(&path,raw.as_bytes()).unwrap();assert!(LegacyStoryReceipt::capture(root.path(),7,"ns_300",true).is_err());assert!(StoryRootCustody::capture(root.path()).is_err());
    }
}
#[test]
fn story_receipt_execution_owns_create_new_lock_and_never_deletes_foreign_or_replaced_lock() {
    let root=source();let path=receipt(root.path(),7,Value::Null);let lock=path.with_extension("lock");fs::write(&lock,b"foreign").unwrap();assert!(LegacyStoryReceipt::capture(root.path(),7,"ns_300",false).is_err());assert_eq!(fs::read(&lock).unwrap(),b"foreign");fs::remove_file(&lock).unwrap();
    let captured=LegacyStoryReceipt::capture(root.path(),7,"ns_300",false).unwrap();assert!(lock.exists());replace(&lock);assert!(captured.current().is_err());drop(captured);assert!(lock.exists());assert!(fs::read(&lock).unwrap().is_empty());
}
#[test]
fn story_receipt_owned_lock_cleanup_checks_same_physical_leaf_and_normal_release_removes_only_it() {
    let root=source();let path=receipt(root.path(),7,Value::Null);let captured=LegacyStoryReceipt::capture(root.path(),7,"ns_300",false).unwrap();captured.current().unwrap();assert!(path.with_extension("lock").exists());drop(captured);assert!(!path.with_extension("lock").exists());assert!(path.exists());
    let captured=LegacyStoryReceipt::capture(root.path(),7,"ns_300",false).unwrap();fs::write(path.with_extension("lock"),b"foreign-after-capture").unwrap();drop(captured);assert_eq!(fs::read(path.with_extension("lock")).unwrap(),b"foreign-after-capture");
    // A real Windows sharing denial retains the original durable role lock
    // even when native replacement leaves the target byte-for-byte unchanged.
    let denied=source();let target=receipt(denied.path(),7,Value::Null);let raw=fs::read(&target).unwrap();let owned=LegacyStoryReceipt::capture(denied.path(),7,"ns_300",false).unwrap();
    use std::os::windows::fs::OpenOptionsExt;
    let blocker=OpenOptions::new().read(true).share_mode(1).open(&target).unwrap();
    {let mut state=owned.state().unwrap();let mut value=state.value.clone();value["pending"]=pending_value();assert!(owned.write_owned(&mut state,value).is_err());assert!(state.publication_pending);}
    assert!(owned.current().is_err());drop(owned);assert!(target.with_extension("lock").exists());assert_eq!(fs::read(&target).unwrap(),raw);drop(blocker);
    assert!(LegacyStoryReceipt::capture(denied.path(),7,"ns_300",false).is_err());assert!(StoryRootCustody::capture(denied.path()).is_err());assert_eq!(fs::read(target).unwrap(),raw);
}
#[test]
fn story_receipt_captured_identity_and_root_absence_refuse_equal_byte_replacement_and_late_files() {
    let root=source();let guard=StoryRootCustody::capture(root.path()).unwrap();receipt(root.path(),7,Value::Null);assert!(guard.current().is_err());
    let path=receipt(root.path(),7,Value::Null);let captured=LegacyStoryReceipt::capture(root.path(),7,"ns_300",true).unwrap();let guard=StoryRootCustody::capture(root.path()).unwrap();replace(&path);assert!(captured.current().is_err());assert!(guard.current().is_err());
    // Exercise both actual replacements while retaining the original owner,
    // directory and original file handles; old evidence stays original.
    let normal=source();let target=receipt(normal.path(),7,Value::Null);let owned=LegacyStoryReceipt::capture(normal.path(),7,"ns_300",false).unwrap();let initial=owned.evidence().unwrap();
    let original=owned.state().unwrap().file.as_ref().unwrap().clone();let original_id=original.mark().id.clone();let directory_id=owned.directory.as_ref().unwrap().id().clone();
    {let mut state=owned.state().unwrap();let mut value=state.value.clone();value["pending"]=pending_value();owned.write_owned(&mut state,value).unwrap();assert!(!state.publication_pending);assert!(!state.value["pending"].is_null());
        let mut value=state.value.clone();value["pending"]=Value::Null;owned.write_owned(&mut state,value).unwrap();assert!(!state.publication_pending);assert!(state.value["pending"].is_null());assert_ne!(state.file.as_ref().unwrap().mark().id,original_id);}
    assert_eq!(file_id(&original.0.file).unwrap(),original_id);assert_eq!(file_id(&owned.directory.as_ref().unwrap().held).unwrap(),directory_id);assert_eq!(owned.evidence().unwrap(),initial);owned.current().unwrap();drop(original);drop(owned);assert!(!target.with_extension("lock").exists());StoryRootCustody::capture(normal.path()).unwrap().current().unwrap();
}
#[test]
fn story_root_pending_or_orphan_lock_incomplete_publication_and_unrecognised_leaf_block_source_change_without_mutation() {
    for case in 0..5 {let root=source();let path=receipt(root.path(),7,if case==0{pending_value()}else{Value::Null});let raw=fs::read(&path).unwrap();
        match case {0=>{},1=>fs::write(path.with_extension("lock"),b"").unwrap(),2=>fs::write(path.with_extension("tmp"),b"{}").unwrap(),3=>{let wrong=path.parent().unwrap().join(format!("{}.json","b".repeat(64)));fs::rename(&path,wrong).unwrap();},_=>{fs::create_dir(path.parent().unwrap().join("unaccounted")).unwrap();}}
        assert!(StoryRootCustody::capture(root.path()).is_err(),"{case}");if case!=3 {assert_eq!(fs::read(path).unwrap(),raw);}
    }
}
#[test]
fn story_root_rechecks_every_original_terminal_receipt_and_directory_without_creating_a_database() {
    let root=source();let path=receipt(root.path(),7,Value::Null);receipt(root.path(),9,Value::Null);let guard=StoryRootCustody::capture(root.path()).unwrap();guard.current().unwrap();assert!(!root.path().join("diamond_spending.sqlite3").exists());
    let folder=root.path().join("story_sweep_receipts");let retained=root.path().join("old-root");let original_directory=guard.directory.as_ref().unwrap().id().clone();
    // Keep the original owner and all held handles. Windows permits moving
    // each child, then its now-empty ancestor, then those same children back.
    let mut detached=Vec::new();for (name,file) in &guard.files {let temporary=root.path().join(format!("held-{name}"));fs::rename(folder.join(name),&temporary).unwrap();detached.push((name.clone(),temporary,file.mark().id.clone(),file.raw().to_vec()));}
    fs::rename(&folder,&retained).unwrap();for (name,temporary,id,raw) in detached {let moved=retained.join(name);fs::rename(temporary,&moved).unwrap();let same=SourceFile::capture(&moved,LIMIT).unwrap().unwrap();assert_eq!(same.mark().id,id);assert_eq!(same.raw(),raw);}
    assert_eq!(Directory::capture(&retained).unwrap().id(),&original_directory);assert_eq!(file_id(&guard.directory.as_ref().unwrap().held).unwrap(),original_directory);
    fs::create_dir(&folder).unwrap();fs::write(&path,fs::read(retained.join(path.file_name().unwrap())).unwrap()).unwrap();assert!(guard.current().is_err());assert!(!root.path().join("diamond_spending.sqlite3").exists());
}
