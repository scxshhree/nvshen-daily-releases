//! Original schema/physical owner tests; UNCOMPILED/UNRUN.
use super::*;
fn path(source:&Path,rid:u32)->PathBuf{source.join("pyramid_free_receipts").join(format!("{}.json",crate::legacy_giftcode::role_digest(rid,"ns_300").unwrap()))}
fn write(source:&Path,rid:u32,pending:Value,completed:Value)->PathBuf{let path=path(source,rid);fs::create_dir_all(path.parent().unwrap()).unwrap();fs::write(&path,serde_json::to_vec(&json!({"version":1,"role":[rid,"ns_300"],"pending":pending,"completed":completed})).unwrap()).unwrap();path}
#[test]
fn pyramid_receipt_original_python_four_fields_and_all_slot_bounds_are_retained(){
    let value=json!({"version":1,"role":[7,"ns_300"],"pending":{"camp_id":260137,"end_time":1793629077u32,"day":1},"completed":{"camp_id":260137,"end_time":1793629077u32,"slot":10}});assert!(receipt_value(&value,7,"ns_300").is_ok());
    for field in ["version","role","pending","completed"]{let mut broken=value.clone();broken.as_object_mut().unwrap().remove(field);assert!(receipt_value(&broken,7,"ns_300").is_err());}
    for slot in [0,11]{let mut broken=value.clone();broken["completed"]["slot"]=json!(slot);assert!(receipt_value(&broken,7,"ns_300").is_err());}
    let mut foreign=value.clone();foreign["role"]=json!([9,"ns_300"]);assert!(receipt_value(&foreign,7,"ns_300").is_err());
}
#[test]
fn pyramid_receipt_python_role_digest_uses_original_spacing_and_unicode_escape(){
    let cases:Value=serde_json::from_str(include_str!("../../../../data/giftcode-contract.json")).unwrap();for case in cases["identities"].as_array().unwrap(){assert_eq!(crate::legacy_giftcode::role_digest(case["rid"].as_u64().unwrap()as u32,case["server"].as_str().unwrap()).unwrap(),case["digest"]);}
}
#[test]
fn pyramid_receipt_preview_without_source_leaf_creates_no_folder_lock_or_database(){
    let source=tempfile::tempdir().unwrap();let receipt=LegacyPyramidReceipt::capture(source.path(),7,"ns_300",true).unwrap();receipt.current().unwrap();assert!(!receipt.pending());assert!(receipt.completed().unwrap().is_none());assert!(!source.path().join("pyramid_free_receipts").exists());assert!(!source.path().join("diamond_spending.sqlite3").exists());
}
#[test]
fn pyramid_receipt_owned_lock_is_removed_only_after_clean_unchanged_drop(){
    let source=tempfile::tempdir().unwrap();let receipt=LegacyPyramidReceipt::capture(source.path(),7,"ns_300",false).unwrap();let lock=path(source.path(),7).with_extension("lock");assert!(lock.exists());assert!(LegacyPyramidReceipt::capture(source.path(),7,"ns_300",false).is_err());drop(receipt);assert!(!lock.exists());
}
#[test]
fn pyramid_receipt_old_pending_and_completed_values_survive_preview_and_owned_census(){
    let source=tempfile::tempdir().unwrap();let pending=json!({"camp_id":260137,"end_time":1793629077u32,"day":1});let completed=json!({"camp_id":260137,"end_time":1793629077u32,"slot":6});let target=write(source.path(),7,pending.clone(),completed.clone());let raw=fs::read(&target).unwrap();
    let receipt=LegacyPyramidReceipt::capture(source.path(),7,"ns_300",true).unwrap();assert!(receipt.pending());assert_eq!(receipt.completed().unwrap(),Some(completed));assert_eq!(fs::read(&target).unwrap(),raw);assert!(PyramidRootCustody::capture(source.path()).is_err());
}
#[test]
fn pyramid_receipt_original_tmp_and_lock_files_block_execution_and_update_without_removal(){
    for suffix in ["tmp","lock"]{let source=tempfile::tempdir().unwrap();let target=write(source.path(),7,Value::Null,Value::Null);let foreign=target.with_extension(suffix);fs::write(&foreign,b"foreign").unwrap();assert!(LegacyPyramidReceipt::capture(source.path(),7,"ns_300",false).is_err());assert!(PyramidRootCustody::capture(source.path()).is_err());assert_eq!(fs::read(foreign).unwrap(),b"foreign");}
}
#[test]
fn pyramid_receipt_equal_bytes_foreign_physical_target_is_not_adopted(){
    let source=tempfile::tempdir().unwrap();let target=write(source.path(),7,Value::Null,Value::Null);let receipt=LegacyPyramidReceipt::capture(source.path(),7,"ns_300",true).unwrap();let bytes=fs::read(&target).unwrap();fs::rename(&target,source.path().join("retained.json")).unwrap();fs::write(&target,bytes).unwrap();assert!(receipt.current().is_err());
}
#[test]
fn pyramid_root_full_census_preserves_completed_but_rejects_unknown_and_late_leaf(){
    let source=tempfile::tempdir().unwrap();write(source.path(),7,Value::Null,json!({"camp_id":260137,"end_time":1793629077u32,"slot":6}));let root=PyramidRootCustody::capture(source.path()).unwrap();root.current().unwrap();fs::write(source.path().join("pyramid_free_receipts").join("unknown.json"),b"{}").unwrap();assert!(root.current().is_err());assert!(PyramidRootCustody::capture(source.path()).is_err());
}
