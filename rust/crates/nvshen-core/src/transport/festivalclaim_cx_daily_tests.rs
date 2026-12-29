//! Real current DAILY confirmation remains typed before the actual SQL UPDATE.
use super::*;

#[tokio::test]
async fn festivalclaim_cx_actual_daily_standalone_idle_original_confirmation_passes_shared_festival_guard_api(){
    let donor=fixture::idle_confirm_wait::scenario(true,Change::Control).await;
    let settings=donor.path().join("settings.protected");let journal=donor.path().join("free-rewards-v1.sqlite3");let original=std::fs::read(&journal).unwrap();
    let held=crate::receipts::Journal::replacement_guard_for_settings(&settings).unwrap().unwrap();held.recheck().unwrap();let identity=held.physical_identity().unwrap();assert_eq!(identity["exists"],true);drop(held);
    assert_eq!(std::fs::read(journal).unwrap(),original);
}

#[tokio::test]
async fn festivalclaim_cx_actual_selected_joint_idle_changed_before_stays_attempted_under_shared_festival_guard_api(){
    let donor=fixture::idle_confirm_wait::scenario(false,Change::BeforeRaw).await;
    let settings=donor.path().join("settings.protected");let journal=donor.path().join("free-rewards-v1.sqlite3");let original=std::fs::read(&journal).unwrap();
    assert!(crate::receipts::Journal::replacement_guard_for_settings(&settings).is_err());
    let db=rusqlite::Connection::open_with_flags(&journal,rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();let pending:u32=db.query_row("SELECT COUNT(*) FROM free_reward_receipts WHERE task='hangji' AND state='attempted' AND after_json IS NULL",[],|row|row.get(0)).unwrap();assert_eq!(pending,1);drop(db);
    assert_eq!(std::fs::read(journal).unwrap(),original);
}
