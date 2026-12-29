//! Uses actual existing producer donors. No fabricated pending SQL records.
use super::*;
use super::super::{bossrealm_native_tests::current_combination as boss,endless2_native_tests::current_combination as endless};
#[tokio::test]
async fn blackshop_actual_boss_and_endless_pending_same_role_block_but_foreign_role_can_buy(){
 for kind in[0,1]{for rid in[7,9]{let(_donor,from)=if kind==0{boss::pending_donor(rid).await}else{endless::pending_donor(rid).await};let original=fs::read(&from).unwrap();let fixture=shop_fixture(cart(),0).await;
  endless::copy_native(&from,&fixture.source.join("diamond_spending.sqlite3"),if kind==0{"bossrealm_attempts_v1"}else{"endless2_attempts_v1"});
  let run=shop_run(fixture,ShopWorld::new(),ShopFault::None).await;assert_eq!(run.result.unwrap().done,usize::from(rid==9));assert_eq!(run.trace.writes.len(),usize::from(rid==9));assert_eq!(fs::read(from).unwrap(),original);
 }}
}
#[tokio::test]
async fn blackshop_actual_late_boss_and_endless_pending_after_sql_wait_are_checked_before_wire(){
 for kind in[0,1]{super::revision2::windows::late_native(kind,7).await;}
}

#[tokio::test]
async fn blackshop_actual_unknown_blocks_boss_and_endless_same_role_but_not_other_role(){
 let donor=shop_run(shop_fixture(cart(),0).await,ShopWorld::new(),ShopFault::MissingAck).await;let path=donor.source.join("diamond_spending.sqlite3");let original=fs::read(&path).unwrap();
 for rid in[7,9]{super::super::bossrealm_native_tests::blackshop_reverse(&path,rid).await;super::super::endless2_native_tests::blackshop_reverse(&path,rid).await;}assert_eq!(fs::read(path).unwrap(),original);
}
#[tokio::test]
async fn blackshop_actual_pass_pending_blocks_same_role_alias_and_keeps_original_run(){
 use crate::transport::battlepass_executor::tests::pass_fixture274;
 let root=tempfile::tempdir().unwrap();let source=root.path().join("legacy");fs::create_dir(&source).unwrap();fs::write(source.join("task_params.json"),serde_json::to_vec(&json!({"battlepass":pass_fixture274::options274()})).unwrap()).unwrap();
 let settings=Store::new(root.path().join("settings.protected"));settings.import_folder(None,&source).unwrap();let pending=pass_fixture274::leave_pending274(&settings,root.path(),&source).await;
 let fixture=shop_fixture(cart(),0).await;fs::copy(source.join("diamond_spending.sqlite3"),fixture.source.join("diamond_spending.sqlite3")).unwrap();let run=shop_run(fixture,ShopWorld::new(),ShopFault::None).await;
 assert_eq!(run.result.unwrap().done,0);assert!(run.trace.writes.is_empty());assert_eq!(pass_fixture274::pending274(&source),pending);
}
#[tokio::test]
async fn blackshop_actual_composite_unknown_blocks_same_role_but_not_other_role_and_reverse_checks_match(){
 for rid in[7,9]{let(_root,from)=super::super::festivalclaim_native_tests::blackshop_bridge::pending_donor(rid).await;
  let fixture=shop_fixture(cart(),0).await;fs::copy(&from,fixture.root.path().join("free-rewards-v1.sqlite3")).unwrap();let run=shop_run(fixture,ShopWorld::new(),ShopFault::None).await;assert_eq!(run.result.unwrap().done,usize::from(rid==9));assert_eq!(run.trace.writes.len(),usize::from(rid==9));}
 let donor=shop_run(shop_fixture(cart(),0).await,ShopWorld::new(),ShopFault::MissingAck).await;let from=donor.source.join("diamond_spending.sqlite3");
 for rid in[7,9]{super::super::festivalclaim_native_tests::blackshop_bridge::reverse_composite(&from,rid).await;}
}

#[tokio::test]
async fn blackshop_actual_unknown_blocks_ordinary_saved_sign_for_same_role_and_allows_different_role(){
    let donor=shop_run(shop_fixture(cart(),0).await,ShopWorld::new(),ShopFault::MissingAck).await;let from=donor.source.join("diamond_spending.sqlite3");let original=fs::read(&from).unwrap();
    for rid in[7,9]{super::super::festivalclaim_native_tests::blackshop_bridge::reverse_ordinary(&from,rid).await;}assert_eq!(fs::read(from).unwrap(),original);
}
