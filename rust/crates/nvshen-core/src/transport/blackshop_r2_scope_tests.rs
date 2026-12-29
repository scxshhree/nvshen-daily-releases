//! Original native Pass, ordinary and composite receipt matrices.
use super::*;
use super::super::super::festivalclaim_native_tests::blackshop_bridge as free;
#[derive(Clone)]struct StoredTable{table:&'static str,sql:Vec<String>,rows:Vec<Vec<rusqlite::types::Value>>}
impl StoredTable{
 fn capture(path:&Path,table:&'static str)->Self{assert!(["battlepass_runs","free_reward_receipts"].contains(&table));let db=Connection::open_with_flags(path,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
  let mut schema=db.prepare("SELECT sql FROM sqlite_master WHERE tbl_name=? AND type IN ('table','index') AND sql IS NOT NULL ORDER BY type='table' DESC,name").unwrap();let sql=schema.query_map([table],|row|row.get::<_,String>(0)).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();assert!(!sql.is_empty());
  let mut statement=db.prepare(&format!("SELECT * FROM {table} ORDER BY rowid")).unwrap();let columns=statement.column_count();let rows=statement.query_map([],|row|(0..columns).map(|index|row.get(index)).collect::<rusqlite::Result<Vec<_>>>()).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();assert!(!rows.is_empty());Self{table,sql,rows}}
 fn insert(&self,db:&Connection){for sql in &self.sql{db.execute_batch(sql).unwrap();}let placeholders=vec!["?";self.rows[0].len()].join(",");for row in &self.rows{db.execute(&format!("INSERT INTO {} VALUES ({placeholders})",self.table),rusqlite::params_from_iter(row.iter())).unwrap();}}
 fn read(&self,path:&Path)->Vec<Vec<rusqlite::types::Value>>{let db=Connection::open_with_flags(path,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();let mut statement=db.prepare(&format!("SELECT * FROM {} ORDER BY rowid",self.table)).unwrap();let count=statement.column_count();let result=statement.query_map([],|row|(0..count).map(|index|row.get(index)).collect::<rusqlite::Result<Vec<_>>>()).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();result}
}
#[inline(never)]fn forward_free(composite:bool,rid:u32,late:bool)->std::pin::Pin<Box<dyn std::future::Future<Output=()>>>{Box::pin(async move{
 let(_donor,from)=if composite{free::pending_donor(rid).await}else{free::ordinary_pending_donor(rid).await};let original=fs::read(&from).unwrap();let table=StoredTable::capture(&from,"free_reward_receipts");let expected=table.clone();
 let fixture=free::blackshop_saved_alias_fixture(cart()).await;let target=fixture.root.path().join("free-rewards-v1.sqlite3");let hit=Arc::new(AtomicBool::new(false));let reached=hit.clone();let validated=Arc::new(AtomicBool::new(false));let resumed=validated.clone();let mut waiter=None;
 if late{let(done,wait)=std::sync::mpsc::channel();waiter=Some(wait);
  crate::transport::blackshop_native::set_test_hook("cross-reward-before-lock",Box::new(move|_|{
   let db=Connection::open(&target).unwrap();db.execute_batch("BEGIN EXCLUSIVE").unwrap();reached.store(true,Ordering::SeqCst);
   std::thread::spawn(move||{std::thread::sleep(Duration::from_millis(120));table.insert(&db);db.execute_batch("COMMIT").unwrap();done.send(()).unwrap();});
  }));
  crate::transport::blackshop_native::set_owner_test_hook("socket-validated",Box::new(move|owner|{assert_eq!(owner.plan().command(),13407);assert_eq!(owner.plan().values()["order"],11);resumed.store(true,Ordering::SeqCst);}));
 }else{fs::copy(&from,&target).unwrap();}
 let run=shop_run(fixture,ShopWorld::new(),ShopFault::None).await;if let Some(wait)=waiter{wait.recv_timeout(Duration::from_secs(5)).expect("actual cross-reward SQL target was not reached");assert!(hit.load(Ordering::SeqCst));}
 let blocked=composite&&rid==7;assert_eq!(run.result.unwrap().done,usize::from(!blocked));assert_eq!(run.trace.writes.len(),usize::from(!blocked));if late{assert_eq!(validated.load(Ordering::SeqCst),!blocked);}
 assert_eq!(expected.read(&run.root.path().join("free-rewards-v1.sqlite3")),expected.rows);assert_eq!(fs::read(from).unwrap(),original);
})}
#[tokio::test]
async fn blackshop_r2_ordinary_markerless_preserves_taskscope_while_composite_v2_blocks_same_saved_alias(){
 for composite in[false,true]{for rid in[7,9]{for late in[false,true]{forward_free(composite,rid,late).await;}}}
}
#[tokio::test]
async fn blackshop_r2_original_markerless_same_task_negative_and_other_role_positive_are_real_ordinary_senders(){
 for rid in[7,9]{let(_root,from)=free::ordinary_pending_donor(rid).await;free::ordinary_markerless_receiver(&from,rid==7).await;}
}
#[tokio::test]
async fn blackshop_r2_pass_pending_saved_alias_and_other_role_include_real_sql_wait_and_original_rows(){
 use crate::transport::battlepass_executor::tests::pass_fixture274;
 let root=tempfile::tempdir().unwrap();let source=root.path().join("legacy");fs::create_dir(&source).unwrap();fs::write(source.join("task_params.json"),serde_json::to_vec(&json!({"battlepass":pass_fixture274::options274()})).unwrap()).unwrap();
 let settings=Store::new(root.path().join("settings.protected"));settings.import_folder(None,&source).unwrap();let pending=pass_fixture274::leave_pending274(&settings,root.path(),&source).await;let from=source.join("diamond_spending.sqlite3");let data=StoredTable::capture(&from,"battlepass_runs");let original=data.rows.clone();
 // The original Pass donor binds RID7; receivers RID7 alias and RID9 supply
 // the negative and independent-role positive without rewriting that donor.
 for receiver in[7,9]{for late in[false,true]{let complete=shop_run(shop_fixture(cart(),0).await,ShopWorld::new(),ShopFault::None).await;let mut fixture=super::super::boundaries::alias_fixture(&complete.source.join("diamond_spending.sqlite3"),receiver,NOW).await;
  let target=fixture.source.join("diamond_spending.sqlite3");let hit=Arc::new(AtomicBool::new(false));let reached=hit.clone();let resumed=Arc::new(AtomicBool::new(false));let checked=resumed.clone();let mut waiter=None;
  if late{let table=data.clone();let(done,wait)=std::sync::mpsc::channel();waiter=Some(wait);crate::transport::blackshop_native::set_test_hook("socket-before-lock",Box::new(move|_|{let db=Connection::open(&target).unwrap();db.execute_batch("BEGIN EXCLUSIVE").unwrap();reached.store(true,Ordering::SeqCst);std::thread::spawn(move||{std::thread::sleep(Duration::from_millis(120));table.insert(&db);db.execute_batch("COMMIT").unwrap();done.send(()).unwrap();});}));
   crate::transport::blackshop_native::set_owner_test_hook("socket-after-lock",Box::new(move|owner|{assert_eq!(owner.plan().command(),13407);checked.store(true,Ordering::SeqCst);}));
  }else{let db=Connection::open(&target).unwrap();data.insert(&db);}
  let mut world=ShopWorld::new();world.rid=receiver;let run=shop_run(fixture,world,ShopFault::None).await;if let Some(wait)=waiter{wait.recv_timeout(Duration::from_secs(5)).unwrap();assert!(hit.load(Ordering::SeqCst));assert!(resumed.load(Ordering::SeqCst));}
  assert_eq!(run.result.unwrap().done,usize::from(receiver==9));assert_eq!(run.trace.writes.len(),usize::from(receiver==9));assert_eq!(data.read(&run.source.join("diamond_spending.sqlite3")),original);
 }}assert_eq!(pass_fixture274::pending274(&source),pending);
}

#[tokio::test]
async fn blackshop_r2_reverse_ordinary_and_composite_real_sql_wait_check_same_role_alias_and_other_role(){
    let baseline=shop_run(shop_fixture(cart(),0).await,ShopWorld::new(),ShopFault::None).await;assert_eq!(baseline.result.as_ref().unwrap().done,1);let base=baseline.source.join("diamond_spending.sqlite3");
    for rid in[7,9]{let(_donor,from)=super::pending_donor(rid).await;let original=fs::read(&from).unwrap();for composite in[false,true]{free::reverse_late(&from,&base,composite,rid==7).await;}assert_eq!(fs::read(from).unwrap(),original);}
}

#[tokio::test]
async fn blackshop_r2_reverse_boss_endless_real_sql_wait_keep_same_alias_fence_and_other_role_controls(){
    let baseline=shop_run(shop_fixture(cart(),0).await,ShopWorld::new(),ShopFault::None).await;assert_eq!(baseline.result.as_ref().unwrap().done,1);let base=baseline.source.join("diamond_spending.sqlite3");
    let(_donor,from)=super::pending_donor(7).await;let original=fs::read(&from).unwrap();
    // The same original RID7 pending producer is held fixed. RID7 (including
    // its saved alias) must refuse; RID9 is an independent receiver positive.
    for receiver in[7,9]{super::super::super::bossrealm_native_tests::blackshop_reverse_late(&from,&base,receiver).await;super::super::super::endless2_native_tests::blackshop_reverse_late(&from,&base,receiver).await;assert_eq!(fs::read(&from).unwrap(),original);}
}
