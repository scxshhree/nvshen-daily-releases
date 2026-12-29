//! Actual local OS lock/path custody. No game connection or runtime owner factory.
use super::*;

#[test]
fn recruit111_legacy_equal_byte_lock_replacement_cannot_adopt_another_process_lock() {
    let root=tempfile::tempdir().unwrap();let folder=root.path().join("legacy");std::fs::create_dir(&folder).unwrap();
    let identity="a".repeat(64);let original=RecruitGuard::acquire(&folder,&identity).unwrap();
    original.current(&identity).unwrap();let lock=folder.join("unattended.lock");
    let retained=folder.join("unattended.lock.original111");let bytes=std::fs::read(&lock).unwrap();
    std::fs::rename(&lock,&retained).unwrap();std::fs::write(&lock,&bytes).unwrap();
    let replacement=OpenOptions::new().read(true).write(true).open(&lock).unwrap();
    FileExt::try_lock_exclusive(&replacement).unwrap();
    assert!(original.current(&identity).is_err());original.original(&identity).unwrap();
    assert!(retained.exists());assert!(lock.exists());
    assert!(RecruitGuard::acquire(&folder,&identity).is_err());
    FileExt::unlock(&replacement).unwrap();
    assert_eq!(std::fs::read(&retained).unwrap(),std::fs::read(&lock).unwrap());
}

#[test]
fn recruit111_legacy_equal_byte_directory_replacement_keeps_original_custody_distinct() {
    let root=tempfile::tempdir().unwrap();let folder=root.path().join("legacy");std::fs::create_dir(&folder).unwrap();
    let identity="b".repeat(64);let original=RecruitGuard::acquire(&folder,&identity).unwrap();
    let bytes=std::fs::read(folder.join("unattended.lock")).unwrap();let retained=root.path().join("legacy.original111");
    let held_child=root.path().join("held-original-lock111");
    std::fs::rename(folder.join("unattended.lock"),&held_child).unwrap();
    std::fs::rename(&folder,&retained).unwrap();
    std::fs::rename(&held_child,retained.join("unattended.lock")).unwrap();
    std::fs::create_dir(&folder).unwrap();
    std::fs::write(folder.join("unattended.lock"),&bytes).unwrap();
    let replacement=OpenOptions::new().read(true).write(true).open(folder.join("unattended.lock")).unwrap();
    FileExt::try_lock_exclusive(&replacement).unwrap();
    assert!(original.current(&identity).is_err());original.original(&identity).unwrap();
    assert!(retained.is_dir());assert!(folder.is_dir());
    FileExt::unlock(&replacement).unwrap();
    assert_eq!(std::fs::read(retained.join("unattended.lock")).unwrap(),std::fs::read(folder.join("unattended.lock")).unwrap());
}

#[test]
fn recruit_current_readonly_preflight_keeps_absent_lock_and_rejects_late_creation(){
    let root=tempfile::tempdir().unwrap();let id="c".repeat(64);
    let guard=crate::legacy_admission::PreflightGuard::capture(root.path(),&id,"recruit").unwrap();
    guard.check_task(&id,"recruit").unwrap();let lock=root.path().join("unattended.lock");assert!(!lock.exists());
    std::fs::write(&lock,b"").unwrap();assert!(guard.check_task(&id,"recruit").is_err());assert_eq!(std::fs::read(lock).unwrap(),b"");
}
#[test]
fn recruit_current_readonly_preflight_preserves_existing_pending_and_shared_lock(){
    let root=tempfile::tempdir().unwrap();let id="d".repeat(64);let lock=root.path().join("unattended.lock");std::fs::write(&lock,b"original lock").unwrap();
    let guard=crate::legacy_admission::PreflightGuard::capture(root.path(),&id,"recruit").unwrap();
    let other=OpenOptions::new().read(true).write(true).open(&lock).unwrap();assert!(FileExt::try_lock_exclusive(&other).is_err());
    let state=root.path().join("unattended.json");std::fs::write(&state,serde_json::to_vec(&serde_json::json!({"schema":1,"enabled":false,"roles":{(id.clone()):{"daily_state":"blocked"}}})).unwrap()).unwrap();
    assert!(guard.check_task(&id,"recruit").is_err());drop(guard);
    assert!(crate::legacy_admission::PreflightGuard::capture(root.path(),&id,"recruit").is_err());
    assert_eq!(std::fs::read(lock).unwrap(),b"original lock");assert!(state.exists());
}
