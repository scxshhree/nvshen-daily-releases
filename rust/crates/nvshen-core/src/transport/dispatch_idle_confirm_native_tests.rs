//! Actual saved service / Actor / 13018 cases; requires production qualification.
use super::*;
use crate::receipts::idle_confirm_wait_fixture::Change;
#[tokio::test]
async fn selected_joint_idle_confirm_lock_wait_legal_cycle_change_keeps_attempted_and_blocks_replacement(){
    let _=fixture::idle_confirm_wait::scenario(false,Change::Cycle).await;
}
#[tokio::test]
async fn selected_joint_idle_confirm_lock_wait_before_raw_change_keeps_attempted_and_blocks_replacement(){
    let _=fixture::idle_confirm_wait::scenario(false,Change::BeforeRaw).await;
}
#[tokio::test]
async fn selected_joint_idle_confirm_same_original_row_succeeds_after_real_lock_wait(){
    let _=fixture::idle_confirm_wait::scenario(false,Change::Control).await;
}
#[tokio::test]
async fn daily_standalone_idle_confirm_lock_wait_legal_cycle_change_keeps_attempted_and_blocks_replacement(){
    let _=fixture::idle_confirm_wait::scenario(true,Change::Cycle).await;
}
#[tokio::test]
async fn daily_standalone_idle_confirm_lock_wait_before_raw_change_keeps_attempted_and_blocks_replacement(){
    let _=fixture::idle_confirm_wait::scenario(true,Change::BeforeRaw).await;
}
#[tokio::test]
async fn daily_standalone_idle_confirm_same_original_row_succeeds_after_real_lock_wait(){
    let _=fixture::idle_confirm_wait::scenario(true,Change::Control).await;
}
#[tokio::test]
async fn joint_independent_idle_confirm_lock_wait_legal_cycle_change_keeps_dispatch_prefix_and_attempted(){
    let _=fixture::idle_confirm_wait::scenario_phase(false,true,Change::Cycle).await;
}
#[tokio::test]
async fn joint_independent_idle_confirm_lock_wait_before_raw_change_keeps_dispatch_prefix_and_attempted(){
    let _=fixture::idle_confirm_wait::scenario_phase(false,true,Change::BeforeRaw).await;
}
#[tokio::test]
async fn joint_independent_idle_confirm_same_original_row_succeeds_after_real_lock_wait(){
    let _=fixture::idle_confirm_wait::scenario_phase(false,true,Change::Control).await;
}

#[path="festivalclaim_cx_daily_tests.rs"]mod current_festival;
