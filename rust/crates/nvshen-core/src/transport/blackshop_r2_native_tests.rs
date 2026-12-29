//! BS01–06 definitions use the actual original service / Actor / native peer.
//! This author has not compiled or executed them.
use super::*;
use std::sync::{Arc,Mutex,atomic::{AtomicBool,Ordering}};
fn pointer(source:&Path)->PathBuf {source.join("blackshop_receipts").join(format!("{}.json",crate::legacy_giftcode::role_digest(7,"ns_300").unwrap()))}
fn history(source:&Path)->PathBuf {source.join("blackshop_receipts/history").join(crate::legacy_giftcode::role_digest(7,"ns_300").unwrap())}
fn document(path:&Path)->Value {serde_json::from_slice(&fs::read(path).unwrap()).unwrap()}
fn prior_confirmed(fixture:&Fixture){let path=pointer(&fixture.source);fs::create_dir_all(path.parent().unwrap()).unwrap();
 fs::write(path,serde_json::to_vec(&json!({"schema":1,"identity":[7,"ns_300"],"state":"confirmed","operationId":"old-operation","command":13407,
  "startedAt":"2000-01-01T00:00:00+00:00","confirmedAt":"2000-01-01T00:00:01+00:00","beforeQuantity":91,"afterQuantity":92,
  "before":{"item_list":[{"order":999}]},"after":{"item_list":[{"order":999}]},"reply":{"code":1,"type":4,"order":999,"num":1},
  "beforeAssets":{"coin":3},"afterAssets":{"coin":2},"nativeFacts":{"stale":true},"nativeTerminal":"complete","nativeAfter":{"stale":true},"opaque":{"null":null,"false":false,"zero":0}})).unwrap()).unwrap();}
fn two_slots()->ShopWorld {let mut world=ShopWorld::new();world.shelf["item_list"]=json!([shop_offer(14001,11,1,100),shop_offer(14001,12,1,100)]);world.shelf["num"]=json!(2);world}
#[tokio::test]
async fn blackshop_r2_preview_decrements_explicit_one_two_slots_but_auto_coin_remains_unlimited(){
 for auto in[false,true]{for count in[1,2]{for dry in[false,true]{let mut options=cart();options["auto_coin"]=json!(auto);options["items"]=json!(format!("14001:{count}"));options["dry_run"]=json!(dry);
  let mut world=two_slots();world.shelf["item_list"].as_array_mut().unwrap().push(shop_offer(14001,13,1,100));world.shelf["num"]=json!(3);
  let run=shop_run(shop_fixture(options,0).await,world,ShopFault::None).await;let result=run.result.unwrap();let expected=if auto{3}else{count};
  if dry{assert_eq!(result.done,0);assert!(run.trace.writes.is_empty());assert_eq!(result.evidence[0]["planned"].as_array().unwrap().len(),expected);assert!(result.evidence[0]["planned"].as_array().unwrap().iter().all(|row|row["num"]==1&&row["cost"]==100));assert!(!run.source.join("diamond_spending.sqlite3").exists());}
  else{assert_eq!(result.done,expected);assert_eq!(run.trace.writes.len(),expected);assert_eq!(shop_rows(&run.source.join("diamond_spending.sqlite3")).len(),expected);}
 }}}
}
#[tokio::test]
async fn blackshop_r2_second_missing_ack_has_only_current_pending_fields_and_retains_first_confirmed_prefix(){
 let mut options=cart();options["items"]=json!("14001:2");let fixture=shop_fixture(options,0).await;prior_confirmed(&fixture);
 let run=shop_run(fixture,two_slots(),ShopFault::SecondMissingAck).await;let result=run.result.as_ref().unwrap();assert_eq!(result.done,1);assert_eq!(result.kind,Kind::Pending);assert_eq!(run.trace.writes.len(),2);
 let rows=shop_rows(&run.source.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),2);assert_eq!(rows[0]["state"],"complete");assert_eq!(rows[1]["state"],"wire_entered");
 let current=document(&pointer(&run.source));assert_eq!(current["state"],"pending");assert_eq!(current["operationId"],rows[1]["before"]["attempt"]);assert_eq!(current["target"]["order"],12);assert_eq!(current["beforeQuantity"],2);
 for key in["reply","after","afterAssets","afterQuantity","confirmedAt","nativeFacts","nativeTerminal","nativeAfter"]{assert!(current.get(key).is_none(),"old operation field leaked: {key}");}
 assert_ne!(current["startedAt"],"2000-01-01T00:00:00+00:00");assert_eq!(current["opaque"],json!({"null":null,"false":false,"zero":0}));
 let entries=fs::read_dir(history(&run.source)).unwrap().collect::<Result<Vec<_>,_>>().unwrap();assert_eq!(entries.len(),1);let first=document(&entries[0].path());assert_eq!(first["operationId"],rows[0]["before"]["attempt"]);assert_eq!(first["reply"]["order"],11);assert_eq!(first["afterAssets"]["coin"],9_999_900);assert_eq!(first["afterQuantity"],2);
 let old_pointer=fs::read(pointer(&run.source)).unwrap();let original_rows=fs::read(run.source.join("diamond_spending.sqlite3")).unwrap();let ShopRun{root,source,settings,accounts,..}=run;
 let retry=shop_run(Fixture::bind(root,source,accounts,settings,Purpose::Manual).await,two_slots(),ShopFault::None).await;assert_eq!(retry.result.unwrap().done,0);assert!(retry.trace.writes.is_empty());assert_eq!(fs::read(pointer(&retry.source)).unwrap(),old_pointer);assert_eq!(fs::read(retry.source.join("diamond_spending.sqlite3")).unwrap(),original_rows);
}
#[tokio::test]
async fn blackshop_r2_each_successful_operation_history_has_current_reply_shelf_assets_quantity_and_timestamps(){
 let mut options=cart();options["items"]=json!("14001:2");let fixture=shop_fixture(options,0).await;prior_confirmed(&fixture);let run=shop_run(fixture,two_slots(),ShopFault::None).await;
 assert_eq!(run.result.unwrap().done,2);let rows=shop_rows(&run.source.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),2);assert!(rows.iter().all(|row|row["state"]=="complete"));
 for (index,row)in rows.iter().enumerate(){let id=row["before"]["attempt"].as_str().unwrap();let value=document(&history(&run.source).join(format!("{id}.json")));assert_eq!(value["operationId"],id);assert_eq!(value["reply"]["order"],11+index);assert_eq!(value["target"]["order"],11+index);assert_eq!(value["reply"]["code"],1);assert_eq!(value["beforeQuantity"],2*index);assert_eq!(value["afterQuantity"],2*(index+1));assert_eq!(value["afterAssets"]["coin"],10_000_000-100*(index+1));assert!(value["after"].get("item_list").is_some());assert!(value["after"].get("shelf").is_none());assert!(value["after"].get("msg").is_some());
  let started=chrono::DateTime::parse_from_rfc3339(value["startedAt"].as_str().unwrap()).unwrap();let confirmed=chrono::DateTime::parse_from_rfc3339(value["confirmedAt"].as_str().unwrap()).unwrap();assert!(confirmed>=started);assert_eq!(value["nativeTerminal"],"complete");assert_eq!(value["nativeMirrorPending"],false);assert_eq!(value["opaque"],json!({"null":null,"false":false,"zero":0}));}
 let pointer=document(&pointer(&run.source));assert_eq!(pointer["operationId"],rows[1]["before"]["attempt"]);assert_eq!(pointer["reply"]["order"],12);
}
#[tokio::test]
async fn blackshop_r2_history_failure_after_sql_commit_keeps_pending_pointer_prefix_restart_and_update_fences(){
 let fixture=shop_fixture(cart(),0).await;let source=fixture.source.clone();let hit=Arc::new(AtomicBool::new(false));let observed=hit.clone();
 crate::transport::blackshop_native::set_owner_test_hook("before-mirror-clear",Box::new(move|owner|{assert_eq!(owner.plan().command(),13407);let db=Connection::open(owner.path()).unwrap();let state:String=db.query_row("SELECT record_json FROM blackshop_attempts_v1 WHERE id=?",[owner.attempt().simple().to_string()],|row|row.get(0)).unwrap();assert_eq!(serde_json::from_str::<Value>(&state).unwrap()["state"],"complete");fs::write(source.join("blackshop_receipts/history"),b"same-name history file").unwrap();observed.store(true,Ordering::SeqCst);}));
 let run=shop_run(fixture,ShopWorld::new(),ShopFault::None).await;assert!(hit.load(Ordering::SeqCst));let result=run.result.as_ref().unwrap();assert_eq!(result.done,1);assert_eq!(result.kind,Kind::Pending);assert_eq!(run.trace.writes.len(),1);assert_eq!(shop_rows(&run.source.join("diamond_spending.sqlite3"))[0]["state"],"complete");assert_eq!(document(&pointer(&run.source))["state"],"pending");assert_eq!(document(&pointer(&run.source))["reply"]["order"],11);
 // Remove only the deliberately injected temporary file; pending itself must
 // still block source/update and service restart, independently of bad layout.
 fs::remove_file(run.source.join("blackshop_receipts/history")).unwrap();let original=fs::read(pointer(&run.source)).unwrap();assert!(run.settings.guildboss_replacement_guard().is_err());let destination=run.root.path().join("replacement");fs::create_dir(&destination).unwrap();fs::write(destination.join("task_params.json"),b"{}").unwrap();let saved=run.settings.snapshot().unwrap();assert!(run.settings.import_folder(saved.revision.as_deref(),&destination).is_err());
 let ShopRun{root,source,settings,accounts,..}=run;let retry=shop_run(Fixture::bind(root,source,accounts,settings,Purpose::Manual).await,ShopWorld::new(),ShopFault::None).await;assert_eq!(retry.result.unwrap().done,0);assert!(retry.trace.writes.is_empty());assert_eq!(document(&pointer(&retry.source))["state"],"pending");assert_eq!(fs::read(pointer(&retry.source)).unwrap(),original);assert!(retry.settings.guildboss_replacement_guard().is_err());
}

#[tokio::test]
async fn blackshop_r2_confirmed_pointer_physical_failure_after_history_keeps_pending_and_complete_sql(){
 let fixture=shop_fixture(cart(),0).await;let source=fixture.source.clone();let reached=Arc::new(AtomicBool::new(false));let hit=reached.clone();
 crate::transport::blackshop_native::set_owner_test_hook("python-history-persisted",Box::new(move|owner|{let path=pointer(&source);let pending=document(&path);assert_eq!(pending["state"],"pending");assert_eq!(pending["operationId"],owner.attempt().simple().to_string());assert!(history(&source).join(format!("{}.json",owner.attempt().simple())).exists());equal_replace(&path);hit.store(true,Ordering::SeqCst);}));
 let run=shop_run(fixture,ShopWorld::new(),ShopFault::None).await;assert!(reached.load(Ordering::SeqCst));assert_eq!(run.result.as_ref().unwrap().done,1);assert_eq!(run.result.as_ref().unwrap().kind,Kind::Pending);assert_eq!(run.trace.writes.len(),1);assert_eq!(shop_rows(&run.source.join("diamond_spending.sqlite3"))[0]["state"],"complete");assert_eq!(document(&pointer(&run.source))["state"],"pending");assert_eq!(fs::read_dir(history(&run.source)).unwrap().count(),1);assert!(run.settings.guildboss_replacement_guard().is_err());
 let ShopRun{root,source,settings,accounts,..}=run;let retry=shop_run(Fixture::bind(root,source,accounts,settings,Purpose::Manual).await,ShopWorld::new(),ShopFault::None).await;assert_eq!(retry.result.unwrap().done,0);assert!(retry.trace.writes.is_empty());assert_eq!(fs::read_dir(history(&retry.source)).unwrap().count(),1);
}

#[path="blackshop_r2_windows_tests.rs"]pub(super) mod windows;

pub(crate) fn pending_donor(rid:u32)->std::pin::Pin<Box<dyn std::future::Future<Output=(tempfile::TempDir,PathBuf)>>>{Box::pin(async move{
    let run=if rid==7{shop_run(shop_fixture(cart(),0).await,ShopWorld::new(),ShopFault::MissingAck).await}else{
        let complete=shop_run(shop_fixture(cart(),0).await,ShopWorld::new(),ShopFault::None).await;assert_eq!(complete.result.as_ref().unwrap().done,1);
        let fixture=super::boundaries::alias_fixture(&complete.source.join("diamond_spending.sqlite3"),rid,NOW).await;let mut world=ShopWorld::new();world.rid=rid;shop_run(fixture,world,ShopFault::MissingAck).await
    };assert_eq!(run.result.as_ref().unwrap().kind,Kind::Pending);assert_eq!(run.trace.writes.len(),1);let path=run.source.join("diamond_spending.sqlite3");assert!(shop_rows(&path).iter().any(|row|row["before"]["role"]["rid"]==rid&&row["state"]!="complete"));(run.root,path)
})}
#[tokio::test]
async fn blackshop_r2_reverse_pass_same_role_alias_other_role_and_real_late_handoff_keep_typed_own_chain(){
    for rid in[7,9]{let(_root,from)=pending_donor(rid).await;for late in[false,true]{crate::transport::battlepass_executor::tests::pass_fixture274::blackshop_reverse(&from,rid==7,late).await;}}
}

#[path="blackshop_r2_scope_tests.rs"]mod scope_matrix;

#[tokio::test]
async fn blackshop_r2_actual_python_msvcrt_role_lock_overlaps_native_fs2_and_other_role_is_independent(){
 let fixture=shop_fixture(cart(),0).await;let reached=Arc::new(AtomicBool::new(false));let observed=reached.clone();
 crate::transport::blackshop_native::set_owner_test_hook("before-journal-create",Box::new(move|owner|{
  let source=owner.admission().source_folder().unwrap();let role=crate::legacy_giftcode::role_digest(7,"ns_300").unwrap();let other=crate::legacy_giftcode::role_digest(9,"ns_300").unwrap();
  let script="import msvcrt,sys\nf=open(sys.argv[1],'a+b')\nf.seek(0,2)\nif f.tell()==0:\n f.write(b'0');f.flush()\nf.seek(0)\ntry:\n msvcrt.locking(f.fileno(),msvcrt.LK_NBLCK,1)\nexcept OSError:\n sys.exit(3)\nmsvcrt.locking(f.fileno(),msvcrt.LK_UNLCK,1)\nsys.exit(0)\n";
  let python=std::env::var_os("NVSHEN_TEST_PYTHON").unwrap_or_else(||"python".into());
  let same=std::process::Command::new(&python).arg("-c").arg(script).arg(source.join("blackshop_receipts").join(format!("{role}.lock"))).status().unwrap();assert_eq!(same.code(),Some(3),"Python's original byte-range lock must overlap the held native role lock");
  let unrelated=std::process::Command::new(&python).arg("-c").arg(script).arg(source.join("blackshop_receipts").join(format!("{other}.lock"))).status().unwrap();assert_eq!(unrelated.code(),Some(0));
  let lock_only=script.replace("if f.tell()==0:\n f.write(b'0');f.flush()\n","");
  let caretaker=std::process::Command::new(&python).arg("-c").arg(lock_only).arg(source.join("unattended.lock")).status().unwrap();assert_eq!(caretaker.code(),Some(3));observed.store(true,Ordering::SeqCst);
 }));
 let run=shop_run(fixture,ShopWorld::new(),ShopFault::None).await;assert!(reached.load(Ordering::SeqCst));assert_eq!(run.result.unwrap().done,1);assert_eq!(run.trace.writes.len(),1);
}

#[tokio::test]
async fn blackshop_r2_same_currency_atomic_negative_zero_positive_and_separate_gross_reject_extra_refund(){
 for quantity in[2,100,150]{for fault in[ShopFault::None,ShopFault::SameCurrencyGross,ShopFault::SameCurrencyRefund]{let mut options=cart();options["items"]=json!("1:1");let mut world=ShopWorld::new();let mut target=shop_offer(1,11,1,100);target["item_num"]=json!(quantity);world.shelf["item_list"]=json!([target]);
  let run=shop_run(shop_fixture(options,0).await,world,fault).await;let failed=fault==ShopFault::SameCurrencyRefund;assert_eq!(run.result.unwrap().done,usize::from(!failed));assert_eq!(run.trace.writes.len(),1);let rows=shop_rows(&run.source.join("diamond_spending.sqlite3"));assert_eq!(rows[0]["state"]=="complete",!failed);
 }}
}

#[tokio::test]
async fn blackshop_r2_actual_full_hundred_purchase_bound_preserves_exact_budget_and_stops_without_101st_wire(){
 let options=json!({"auto_coin":true,"auto_refresh":true,"max_refresh":30,"coin_budget":100_000,"coin_reserve":0,"allow_paid":true,"diamond_budget":1000});let mut world=ShopWorld::new();let offers=(1..=6).map(|order|shop_offer(14000+order,order,1,100)).collect::<Vec<_>>();world.shelf["item_list"]=json!(offers);world.shelf["num"]=json!(6);world.refresh_items=offers;
 let run=shop_run(shop_fixture(options,1000).await,world,ShopFault::RollingShelf).await;assert_eq!(run.result.unwrap().done,100);assert_eq!(run.trace.writes.iter().filter(|(command,_)|*command==13407).count(),100);assert_eq!(run.trace.writes.iter().filter(|(command,_)|*command==13405).count(),16);
 let rows=shop_rows(&run.source.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),116);assert!(rows.iter().all(|row|row["state"]=="complete"));let final_record=rows.last().unwrap();assert_eq!(final_record["before"]["plan"]["progress"]["purchases"],99);assert_eq!(final_record["known"]["facts"]["coinSpent"],100);assert_eq!(fs::read_dir(history(&run.source)).unwrap().count(),116);
}
#[tokio::test]
async fn blackshop_r2_actual_thirty_refresh_bound_keeps_free_first_then_original_twenty_diamond_cost(){
 let options=json!({"auto_coin":false,"items":"14001:1","auto_refresh":true,"max_refresh":30,"allow_paid":true,"diamond_budget":1000});let mut world=ShopWorld::new();world.shelf["item_list"]=json!([]);world.shelf["num"]=json!(0);
 // Five free plus25*20 paid needs500. The ordinary fixture deliberately
 // retains its440 day limit; only this full30 positive is explicitly funded.
 let fixture=shop_fixture_day_limit(options,1000,1000).await;let saved=fixture.settings.snapshot().unwrap();assert_eq!(saved.care["spending"]["day_limit"],1000);
 let run=shop_run(fixture,world,ShopFault::None).await;assert_eq!(run.result.unwrap().done,0);assert_eq!(run.trace.writes.len(),30);assert!(run.trace.writes.iter().all(|(command,_)|*command==13405));let rows=shop_rows(&run.source.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),30);assert!(rows.iter().all(|row|row["state"]=="complete"));assert_eq!(rows[4]["known"]["facts"]["diamondSpent"],0);assert_eq!(rows[5]["known"]["facts"]["diamondSpent"],20);
 let db=Connection::open(run.source.join("diamond_spending.sqlite3")).unwrap();assert_eq!(db.query_row::<u64,_,_>("SELECT SUM(spent) FROM entries WHERE state='confirmed'",[],|row|row.get(0)).unwrap(),500);assert_eq!(fs::read_dir(history(&run.source)).unwrap().count(),30);
}

#[tokio::test]
async fn blackshop_r2_same_bid_material_stacks_are_counted_from_complete_original_bag(){
 let options=json!({"auto_coin":false,"items":"14001:1","auto_refresh":false});let mut world=ShopWorld::new();world.bag=vec![shop_item(801,10004,12),shop_item(802,10004,8)];world.shelf["item_list"]=json!([shop_offer(14001,11,10004,2)]);
 let run=shop_run(shop_fixture(options,0).await,world,ShopFault::None).await;assert_eq!(run.result.unwrap().done,1);assert_eq!(run.trace.writes.len(),1);assert_eq!(shop_rows(&run.source.join("diamond_spending.sqlite3"))[0]["known"]["facts"]["grossDebits"]["10004"],2);
}
#[tokio::test]
async fn blackshop_r2_postread_cross_window_full_bag_and_late_item_tail_cannot_repair_original_delivery(){
 for fault in[ShopFault::CrossWindowBag,ShopFault::LateBagTail]{let run=shop_run(shop_fixture(cart(),0).await,ShopWorld::new(),fault).await;assert_eq!(run.result.unwrap().done,0);assert_eq!(run.trace.writes.len(),1);let write=run.trace.commands.iter().position(|command|*command==13407).unwrap();assert!(run.trace.commands[write+1..].contains(&13403));assert_ne!(shop_rows(&run.source.join("diamond_spending.sqlite3"))[0]["state"],"complete");}
}

#[tokio::test]
async fn blackshop_current_pure_replay_reuse_still_reads_changed_raw_and_each_linked_spending_entry(){
    let mut options=cart();options["allow_diamonds"]=json!(true);let mut world=ShopWorld::new();world.shelf["item_list"]=json!([shop_offer(14001,11,3,80)]);
    let run=shop_run(shop_fixture(options,1000).await,world,ShopFault::None).await;assert_eq!(run.result.as_ref().unwrap().done,1);assert_eq!(run.trace.writes.len(),1);
    let path=run.source.join("diamond_spending.sqlite3");let identity=crate::spending::identity("recruit71","gjx",7,"ns_300").unwrap();let journal=crate::economic::Journal::for_role(&path,&identity,7,"ns_300").unwrap();
    assert!(!journal.blackshop_pending().unwrap());assert!(!journal.blackshop_pending().unwrap());
    let db=Connection::open(&path).unwrap();db.execute("UPDATE entries SET spent=79 WHERE category='merchant'",[]).unwrap();assert!(journal.blackshop_pending().is_err());
    db.execute("UPDATE entries SET spent=80 WHERE category='merchant'",[]).unwrap();assert!(!journal.blackshop_pending().unwrap());
    let(id,raw):(String,String)=db.query_row("SELECT id,record_json FROM blackshop_attempts_v1",[],|r|Ok((r.get(0)?,r.get(1)?))).unwrap();let mut value:Value=serde_json::from_str(&raw).unwrap();value["known"]["facts"]["coinSpent"]=json!(999);
    db.execute("UPDATE blackshop_attempts_v1 SET record_json=? WHERE id=?",rusqlite::params![serde_json::to_string(&value).unwrap(),id]).unwrap();assert!(journal.blackshop_pending().is_err());
    db.execute("UPDATE blackshop_attempts_v1 SET record_json=? WHERE id=?",rusqlite::params![raw,id]).unwrap();assert!(!journal.blackshop_pending().unwrap());
}
