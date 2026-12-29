//! Four real producer directions, same aliases and distinct roles, final SQL waits.
use super::*;
use super::super::festivalclaim_native_tests::guildsecret_cross_peers as free;
// Keep the donor/receiver state machines on their own heap allocation. The
// original default-stack test must not inline every nested fixture future.
#[inline(never)]
fn receive_free(composite:bool,rid:u32,late:bool)->std::pin::Pin<Box<dyn std::future::Future<Output=()>>>{
 Box::pin(receive_free_inner(composite,rid,late))
}
async fn receive_free_inner(composite:bool,rid:u32,late:bool){
 let(_donor,source)=free::pending_donor(rid,composite).await;let original=fs::read(&source).unwrap();
 let mut value=options();value["claim"]=json!(false);value["challenge"]=json!(true);value["max_actions"]=json!(1);
 let f=fixture_alias(value,7,None,NOW,"secret-cross-alias").await;let target=f.root.path().join("free-rewards-v1.sqlite3");free::copy_free(&source,&target,!late);
 let _busy_reset=crate::transport::helper_current_sql_fixture::Reset;
 let done=if late{let target=target.clone();let source=source.clone();let(proof,hook)=crate::transport::helper_current_sql_fixture::busy_delayed_with(Vec::new(),Box::new(move|db|free::insert_free_on_connection(&source,db)));
  crate::transport::guildsecret_native::set_test_hook("before-socket-enter",Box::new(move|_|hook(&target)));Some(proof)
 }else{None};
 let run=execute(f,World::new(7),Fault::None).await;if let Some(proof)=done{proof.finish();}
 if rid==7{assert_eq!(run.batch.as_ref().unwrap().results[0].done,0);assert!(run.trace.writes.is_empty());assert_eq!(run.trace.final_vitality,2000);assert!(rows(&run.source.join("diamond_spending.sqlite3")).iter().all(|row|row["state"]!="complete"));}
 else{assert_eq!(run.batch.as_ref().unwrap().results[0].done,1);assert_eq!(run.trace.writes.len(),1);assert_eq!(rows(&run.source.join("diamond_spending.sqlite3"))[0]["state"],"complete");}
 assert_eq!(fs::read(source).unwrap(),original);
}
#[tokio::test]async fn guildsecret_ordinary_real_unknown_same_alias_blocks_after_final_cross_sql_wait_other_role_runs(){for rid in[7,9]{receive_free(false,rid,true).await;}}
#[tokio::test]async fn guildsecret_composite_real_unknown_same_alias_blocks_after_final_cross_sql_wait_other_role_runs(){for rid in[7,9]{receive_free(true,rid,true).await;}}
#[tokio::test]async fn guildsecret_original_ordinary_and_composite_unknown_block_before_final_wire_after_restart(){for composite in[false,true]{receive_free(composite,7,false).await;}}
async fn pending_secret(rid:u32)->(tempfile::TempDir,PathBuf){
 let mut value=options();value["claim"]=json!(false);value["challenge"]=json!(true);value["max_actions"]=json!(1);
 let run=execute(fixture(value,rid,None,NOW).await,World::new(rid),Fault::MissingAck).await;
 assert_eq!(run.trace.writes.len(),1);let path=run.source.join("diamond_spending.sqlite3");assert_eq!(rows(&path)[0]["state"],"wire_entered");(run.root,path)
}
#[tokio::test]async fn guildsecret_real_unknown_blocks_ordinary_alias_final_cross_sql_wait_other_role_is_independent(){for rid in[7,9]{let(_donor,path)=pending_secret(rid).await;free::receive_guildsecret(&path,rid,false,true).await;}}
#[tokio::test]async fn guildsecret_real_unknown_blocks_composite_alias_final_cross_sql_wait_other_role_is_independent(){for rid in[7,9]{let(_donor,path)=pending_secret(rid).await;free::receive_guildsecret(&path,rid,true,true).await;}}
#[tokio::test]async fn guildsecret_real_unknown_survives_restart_in_both_reverse_free_senders(){for composite in[false,true]{let(_donor,path)=pending_secret(7).await;free::receive_guildsecret(&path,7,composite,false).await;}}
#[tokio::test]async fn guildsecret_attached_free_schema_trigger_raw_and_row_identity_corruption_never_reaches_socket(){
 for sql in["UPDATE free_reward_receipts SET before_json=before_json||' '","UPDATE free_reward_receipts SET id='not-original-id'","UPDATE free_reward_receipts SET identity='not-original-identity'","CREATE TRIGGER foreign_change AFTER INSERT ON free_reward_receipts BEGIN SELECT 1; END","CREATE INDEX foreign_index ON free_reward_receipts(identity)"]{
  let(_donor,source)=free::pending_donor(9,false).await;let mut value=options();value["claim"]=json!(false);value["challenge"]=json!(true);
  let f=fixture(value,7,None,NOW).await;let target=f.root.path().join("free-rewards-v1.sqlite3");free::copy_free(&source,&target,true);Connection::open(target).unwrap().execute_batch(sql).unwrap();
  let run=execute(f,World::new(7),Fault::None).await;assert!(run.trace.writes.is_empty());assert_eq!(run.batch.as_ref().unwrap().results[0].done,0);
 }
}
#[tokio::test]async fn guildsecret_attached_free_equal_byte_physical_replacement_after_admission_refuses_zero_wire(){
 let(_donor,source)=free::pending_donor(9,false).await;let mut value=options();value["claim"]=json!(false);value["challenge"]=json!(true);
 let f=fixture(value,7,None,NOW).await;let target=f.root.path().join("free-rewards-v1.sqlite3");free::copy_free(&source,&target,true);
 crate::transport::guildsecret_native::set_test_hook("before-socket-enter",Box::new(move|_|equal_replace(&target)));
 let run=execute(f,World::new(7),Fault::None).await;assert!(run.trace.writes.is_empty());assert_eq!(run.batch.as_ref().unwrap().results[0].done,0);
}
#[tokio::test]async fn guildsecret_reverse_attached_record_raw_schema_trigger_identity_and_physical_changes_refuse_both_free_sockets(){
 for composite in[false,true]{for sql in[Some("UPDATE guildsecret_attempts_v1 SET record_json=record_json||' '"),Some("UPDATE guildsecret_attempts_v1 SET identity='not-original'"),Some("UPDATE guildsecret_attempts_v1 SET role_key='not-original'"),Some("CREATE TRIGGER foreign_change AFTER INSERT ON guildsecret_attempts_v1 BEGIN SELECT 1; END"),Some("CREATE INDEX foreign_index ON guildsecret_attempts_v1(identity)"),None]{let(_donor,path)=pending_secret(9).await;free::receive_corrupt_guildsecret(&path,composite,sql).await;}}
}
#[tokio::test]async fn guildsecret_original_pair_is_sqlite_locked_during_ordinary_and_composite_actual_partial_write(){
 for composite in[false,true]{let(_donor,path)=pending_secret(9).await;free::partial_while_economic_locked(&path,composite).await;}
}
async fn receive_economic(endless:bool,rid:u32){
 let(_donor,source)=if endless{super::super::endless2_native_tests::current_combination::pending_donor(rid).await}else{super::super::bossrealm_native_tests::current_combination::pending_donor(rid).await};
 let original=fs::read(&source).unwrap();let donor=source.clone();let mut value=options();value["claim"]=json!(false);value["challenge"]=json!(true);value["max_actions"]=json!(1);let f=fixture(value,7,None,NOW).await;let destination=f.source.join("diamond_spending.sqlite3");
 crate::transport::guildsecret_native::set_test_hook("before-socket-enter",Box::new(move|_|{if endless{super::super::endless2_native_tests::current_combination::copy_native(&source,&destination,"endless2_attempts_v1");}else{super::super::bossrealm_native_tests::copy_bossrealm_combination_table(&source,&destination,"bossrealm_attempts_v1");}}));
 let run=execute(f,World::new(7),Fault::None).await;if rid==7{assert_eq!(run.batch.as_ref().unwrap().results[0].done,0);assert!(run.trace.writes.is_empty());}else{assert_eq!(run.batch.as_ref().unwrap().results[0].done,1);assert_eq!(run.trace.writes.len(),1);assert_eq!(rows(&run.source.join("diamond_spending.sqlite3"))[0]["state"],"complete");}assert_eq!(fs::read(donor).unwrap(),original);
}
#[tokio::test]async fn guildsecret_actual_final_socket_rejects_original_boss_same_role_alias_and_keeps_other_role_sweep(){for rid in[7,9]{receive_economic(false,rid).await;}}
#[tokio::test]async fn guildsecret_actual_final_socket_rejects_original_endless_same_role_alias_and_keeps_other_role_sweep(){for rid in[7,9]{receive_economic(true,rid).await;}}
