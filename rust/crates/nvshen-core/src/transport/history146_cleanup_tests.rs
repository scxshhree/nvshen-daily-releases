//! Child of original cleanup tests::intent130; no replacement native fixture.
use super::*;

thread_local! {
    static RESERVED146:Cell<bool>=const {Cell::new(false)};
    static RESERVED_SEEN146:Cell<u32>=const {Cell::new(0)};
}
struct HistoryReset146;
impl Drop for HistoryReset146 {fn drop(&mut self){RESERVED146.with(|v|v.set(false));
    crate::transport::recruit_native_read::action::test_history146_raw_import(false);}}

pub(in crate::transport::recruit_native_read::cleanup) fn reserved(path:&Path) {
    if RESERVED146.with(|v|v.replace(false)) {
        crate::transport::recruit_native_read::action::test_history146_cleanup(path,"reserved");
        RESERVED_SEEN146.with(|v|v.set(v.get()+1));
    }
}

async fn paid_cleanup_history(raw:bool) {
    let _reset=HistoryReset146;
    crate::transport::recruit_native_read::action::test_history146_raw_import(raw);
    RESERVED146.with(|v|v.set(true));RESERVED_SEEN146.with(|v|v.set(0));
    let mut fixture=Fixture::configured130(Route130::Paid,Some(Policy130::default())).await;
    let run=fixture.run(World::route130(Route130::Paid),Fault::None).await;
    let report=run.result.as_ref().unwrap();assert!(report.settled,"{}",report.detail);assert!(!report.pending);
    assert_eq!(run.cleanup.len(),1);assert_eq!(run.cleanup[0].state,"complete");
    assert_eq!(run.draw.len(),1);assert_eq!(run.draw[0].state,"complete");
    assert_eq!(RESERVED_SEEN146.with(Cell::get),1);
    let before:Value=serde_json::from_str(&run.cleanup[0].before).unwrap();
    assert_eq!(before["original_before"]["fundingPolicy"]["kind"],if raw{"RawImport"}else{"ExplicitGuiSave"});
    crate::transport::recruit_native_read::action::test_history146_cleanup(&fixture.journal(),"complete");
    assert_eq!(rows(&fixture.journal(),"recruit_cleanup_attempts_v1")[0].before,run.cleanup[0].before);
    assert_eq!(rows(&fixture.journal(),"recruit_draw_attempts_v1")[0].before,run.draw[0].before);
    assert_eq!(entries(&fixture.journal()),1);
}

#[tokio::test]
async fn recruit146_actual_paid_gui_cleanup_reserved_and_completed_provenance_mutations_are_storage_errors() {
    paid_cleanup_history(false).await;
}

#[tokio::test]
async fn recruit146_actual_paid_raw_import_cleanup_reserved_and_completed_keep_original_policy_links() {
    paid_cleanup_history(true).await;
}

#[tokio::test]
async fn recruit146_actual_completed_paid_cleanup_history_survives_current_global_and_role_policy_edits() {
    let _reset=HistoryReset146;
    let mut fixture=Fixture::configured130_with_imported_lock(Route130::Paid,Some(Policy130::default())).await;
    let run=fixture.run(World::route130(Route130::Paid),Fault::None).await;
    assert!(run.result.as_ref().unwrap().settled);assert_eq!(run.cleanup[0].state,"complete");
    let identity=crate::spending::identity("recruit71","gjx",7,"ns_300").unwrap();
    let saved=fixture.settings.snapshot().unwrap();
    fixture.settings.save_care(saved.revision.as_deref(),Some(&identity),care(Policy130 {other:0,..Policy130::default()})).unwrap();
    let saved=fixture.settings.snapshot().unwrap();
    fixture.settings.save_care(saved.revision.as_deref(),None,care(Policy130 {other:0,..Policy130::default()})).unwrap();
    let journal=Journal::for_role(&fixture.journal(),&identity,7,"ns_300").unwrap();
    assert!(journal.recruit_pending().unwrap().is_empty());
    crate::transport::recruit_native_read::action::test_history146_cleanup(&fixture.journal(),"complete");
    assert_eq!(rows(&fixture.journal(),"recruit_cleanup_attempts_v1")[0].before,run.cleanup[0].before);
}
