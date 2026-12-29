//! Original old receipt namespace custody definitions, UNCOMPILED/UNRUN.
use super::*;
fn source()->tempfile::TempDir {tempfile::tempdir().unwrap()}
fn receipt(source:&Path,rid:u32,pending:Value)->PathBuf {let folder=source.join("guildboss_paid_receipts");fs::create_dir_all(&folder).unwrap();let path=folder.join(format!("{}.json",crate::legacy_giftcode::role_digest(rid,"ns_300").unwrap()));
    fs::write(&path,serde_json::to_vec(&json!({"schema":1,"role":[rid,"ns_300"],"pending":pending})).unwrap()).unwrap();path}
#[test]
fn guildbox_paid_root_missing_source_or_receipts_stays_absent_and_late_root_is_never_adopted() {
    let root=source();let missing=root.path().join("missing-source");let guard=PaidRoot::capture(&missing).unwrap();guard.clear().unwrap();assert!(!missing.exists());
    fs::create_dir(&missing).unwrap();assert!(guard.current().is_err());let guard=PaidRoot::capture(&missing).unwrap();receipt(&missing,7,Value::Null);assert!(guard.current().is_err());assert!(!missing.join("diamond_spending.sqlite3").exists());
}
#[test]
fn guildbox_paid_root_all_terminal_files_keep_full_bytes_and_physical_identity_and_unknown_publishers_refuse() {
    let root=source();let path=receipt(root.path(),7,Value::Null);receipt(root.path(),9,Value::Null);let guard=PaidRoot::capture(root.path()).unwrap();guard.clear().unwrap();
    let bytes=fs::read(&path).unwrap();let retained=root.path().join("retained.json");fs::rename(&path,&retained).unwrap();fs::write(&path,&bytes).unwrap();assert!(guard.current().is_err());
    for name in ["tmp-incomplete","orphan.lock","extra.json"] {let root=source();let folder=root.path().join("guildboss_paid_receipts");fs::create_dir(&folder).unwrap();fs::write(folder.join(name),b"{}").unwrap();assert!(PaidRoot::capture(root.path()).is_err());}
}
#[test]
fn guildbox_paid_root_old_pending_is_retained_for_selected_role_checks_but_blocks_global_source_switch_and_update() {
    let root=source();let path=receipt(root.path(),9,json!({"oldUnknown":true}));let bytes=fs::read(&path).unwrap();let guard=PaidRoot::capture(root.path()).unwrap();guard.current().unwrap();assert!(guard.clear().is_err());assert_eq!(fs::read(path).unwrap(),bytes);
    assert!(!root.path().join("diamond_spending.sqlite3").exists());
}
