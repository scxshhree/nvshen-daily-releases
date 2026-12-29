//! Each fault is injected only after the real private native owner reaches it.
use super::*;
use rusqlite::OptionalExtension;
const WINDOWS:[&str;5]=["before-journal-create","handed-sql","wire-sql","socket-before-lock","before-socket-enter"];
#[derive(Clone,Copy,Debug)]enum Mutation{None,Cancel,Source,Account,Database,Packet,Clock}
#[derive(Clone,Debug)]struct WindowObservation {id:String,command:u16,values:Value,before:Value,row:Option<Value>}
fn push(mut peer:&std::net::TcpStream,bytes:&[u8]){
 use std::io::Write;let end=std::time::Instant::now()+Duration::from_secs(1);let mut used=0;
 while used<bytes.len(){match peer.write(&bytes[used..]){Ok(0)=>panic!("original native peer closed before injected input"),Ok(count)=>used+=count,Err(error)if error.kind()==std::io::ErrorKind::WouldBlock=>{assert!(std::time::Instant::now()<end);std::thread::sleep(Duration::from_millis(1));},Err(error)=>panic!("native peer input: {error}")}}
}
fn clone_peer(fixture:&mut Fixture)->std::net::TcpStream{let socket=fixture.peer.take().unwrap().into_std().unwrap();let duplicate=socket.try_clone().unwrap();fixture.peer=Some(TcpStream::from_std(socket).unwrap());duplicate}
fn observe(owner:&crate::transport::blackshop_native::BlackshopOwner)->WindowObservation {
 assert_eq!(owner.plan().command(),13407);assert_eq!(owner.plan().values()["order"],11);assert_eq!(owner.snapshot().role["rid"],7);assert_eq!(owner.plan().amount,100);
 let row=if owner.path().exists(){let db=Connection::open_with_flags(owner.path(),OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();let exists:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='blackshop_attempts_v1')",[],|row|row.get(0)).unwrap();if exists{let raw:Option<String>=db.query_row("SELECT record_json FROM blackshop_attempts_v1 WHERE id=?",[owner.attempt().simple().to_string()],|row|row.get(0)).optional().unwrap();raw.map(|raw|serde_json::from_str(&raw).unwrap())}else{None}}else{None};
 WindowObservation {id:owner.attempt().simple().to_string(),command:owner.plan().command(),values:owner.plan().values(),before:owner.snapshot().evidence(),row}
}
#[inline(never)]fn window_case(point:&'static str,mutation:Mutation)->std::pin::Pin<Box<dyn std::future::Future<Output=()>>>{Box::pin(async move{
 let mut fixture=shop_fixture(cart(),0).await;let source=fixture.source.clone();let account=fixture.accounts.clone();let wire=clone_peer(&mut fixture);let seen=Arc::new(Mutex::new(None));let captured=seen.clone();
 let os_kept_original=Arc::new(Mutex::new(None::<crate::settings::daily_complete::ReceiptJournalCustody>));let kept=os_kept_original.clone();
 crate::transport::blackshop_native::set_owner_test_hook(point,Box::new(move|owner|{
  *captured.lock().unwrap()=Some(observe(owner));
  match mutation {Mutation::None=>{},Mutation::Cancel=>owner.admission().cancel().cancel(),Mutation::Source=>equal_replace(&source.join("task_params.json")),Mutation::Account=>equal_replace(&account),
   Mutation::Database=>if owner.path().exists(){
    let path=owner.path();let bytes=fs::read(path).unwrap();let retained=path.with_extension("blackshop-original");assert!(!retained.exists());
    match fs::rename(path,&retained){
     Ok(())=>{fs::write(path,&bytes).unwrap();assert_eq!(fs::read(path).unwrap(),bytes);},
     Err(error)=>{assert_eq!(error.raw_os_error(),Some(32),"unexpected physical replacement error");assert!(!retained.exists());assert_eq!(fs::read(path).unwrap(),bytes);
      // A live Windows SQLite connection can deny DELETE/rename itself. No
      // replacement was injected: retain that same physical leaf and require
      // the genuine positive original owner, never pretend a swap occurred.
      *kept.lock().unwrap()=Some(crate::settings::daily_complete::ReceiptJournalCustody::capture_existing(path).unwrap());
     },
    }
   }else{fs::write(owner.path(),b"late foreign physical leaf").unwrap();},
   Mutation::Packet=>push(&wire,&frame(13420,json!({"type":4,"count":0,"free_count":4,"refresh_time":0}))),
   Mutation::Clock=>push(&wire,&frame(1199,json!({"time":owner.snapshot().now+86400}))),}
 }));
 let run=shop_run(fixture,ShopWorld::new(),ShopFault::None).await;let selected=seen.lock().unwrap().take().expect("the exact declared real-owner window was not reached");assert_eq!(selected.command,13407);assert_eq!(selected.values["order"],11);assert_eq!(selected.before["assets"]["coin"],10_000_000);
 let stage=selected.row.as_ref().map(|row|row["state"].as_str().unwrap());match point{"before-journal-create"=>assert!(stage.is_none()),"handed-sql"=>assert_eq!(stage,Some("reserved")),"wire-sql"=>assert_eq!(stage,Some("handed")),_=>assert_eq!(stage,Some("wire_entered"))}
 let same_physical=os_kept_original.lock().unwrap().take();
 let result=run.result.unwrap();if matches!(mutation,Mutation::None)||same_physical.is_some(){
  if let Some(original)=same_physical{assert!(matches!(mutation,Mutation::Database));original.current().unwrap();}assert_eq!(result.done,1);assert_eq!(run.trace.writes.len(),1);let rows=shop_rows(&run.source.join("diamond_spending.sqlite3"));assert_eq!(rows[0]["before"]["attempt"],selected.id);assert_eq!(rows[0]["state"],"complete");}
 else{assert_eq!(result.done,0,"{point}/{mutation:?}");assert!(run.trace.writes.is_empty(),"{point}/{mutation:?}");assert!(run.trace.partial.is_empty());}
})}
#[tokio::test]async fn blackshop_r2_all_five_windows_have_actual_owner_positive_canonical_and_one_wire(){for point in WINDOWS{window_case(point,Mutation::None).await;}}
#[tokio::test]async fn blackshop_r2_all_five_windows_cancel_only_after_exact_target_and_keep_zero_wire(){for point in WINDOWS{window_case(point,Mutation::Cancel).await;}}
#[tokio::test]async fn blackshop_r2_all_five_windows_source_and_account_physical_replacement_refuse_after_target(){for point in WINDOWS{for mutation in[Mutation::Source,Mutation::Account]{window_case(point,mutation).await;}}}
#[tokio::test]async fn blackshop_r2_all_five_windows_database_physical_replacement_cannot_adopt_original_owner(){for point in WINDOWS{window_case(point,Mutation::Database).await;}}
#[tokio::test]async fn blackshop_r2_all_five_windows_real_pending_input_is_drained_and_invalidates_old_shelf(){for point in WINDOWS{window_case(point,Mutation::Packet).await;}}
#[tokio::test]async fn blackshop_r2_all_five_windows_native_day_boundary_refuses_without_rebased_clock(){for point in WINDOWS{window_case(point,Mutation::Clock).await;}}

#[derive(Clone)]struct NativeRows {table:&'static str,sql:String,rows:Vec<(String,String,String,String)>}
impl NativeRows {
 fn capture(path:&Path,table:&'static str)->Self {assert!(["bossrealm_attempts_v1","endless2_attempts_v1"].contains(&table));let db=Connection::open_with_flags(path,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();let sql=db.query_row("SELECT sql FROM sqlite_master WHERE name=?",[table],|row|row.get(0)).unwrap();let mut statement=db.prepare(&format!("SELECT id,identity,role_key,record_json FROM {table} ORDER BY rowid")).unwrap();let rows=statement.query_map([],|row|Ok((row.get(0)?,row.get(1)?,row.get(2)?,row.get(3)?))).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();assert!(!rows.is_empty());Self {table,sql,rows}}
 fn insert(&self,db:&Connection){db.execute_batch(&self.sql).unwrap();for row in &self.rows{db.execute(&format!("INSERT INTO {} VALUES (?,?,?,?)",self.table),rusqlite::params![row.0,row.1,row.2,row.3]).unwrap();}}
}
pub(crate) async fn late_native(kind:u8,rid:u32){
 use super::super::super::{bossrealm_native_tests::current_combination as boss,endless2_native_tests::current_combination as endless};
 let(_donor,from)=if kind==0{boss::pending_donor(rid).await}else{endless::pending_donor(rid).await};let saved=fs::read(&from).unwrap();let data=NativeRows::capture(&from,if kind==0{"bossrealm_attempts_v1"}else{"endless2_attempts_v1"});let fixture=shop_fixture(cart(),0).await;
 let begin=Arc::new(AtomicBool::new(false));let resumed=Arc::new(AtomicBool::new(false));let first=begin.clone();let second=resumed.clone();let(done,wait)=std::sync::mpsc::channel();
 let started=Arc::new(Mutex::new(None::<std::time::Instant>));let wrote_at=started.clone();let after=started.clone();let path=fixture.source.join("diamond_spending.sqlite3");let expected=data.rows.clone();let table=data.table;
 crate::transport::blackshop_native::set_owner_test_hook("socket-after-lock",Box::new(move|owner|{let observed=observe(owner);assert_eq!(observed.row.unwrap()["state"],"wire_entered");assert!(after.lock().unwrap().unwrap().elapsed()>=Duration::from_millis(100));second.store(true,Ordering::SeqCst);}));
 crate::transport::blackshop_native::set_test_hook("socket-before-lock",Box::new(move|_|{
  let db=Connection::open(&path).unwrap();db.execute_batch("BEGIN EXCLUSIVE").unwrap();*wrote_at.lock().unwrap()=Some(std::time::Instant::now());first.store(true,Ordering::SeqCst);
  std::thread::spawn(move||{std::thread::sleep(Duration::from_millis(120));data.insert(&db);db.execute_batch("COMMIT").unwrap();done.send(()).unwrap();});
 }));
 let run=shop_run(fixture,ShopWorld::new(),ShopFault::None).await;wait.recv_timeout(Duration::from_secs(5)).expect("receiver must reach actual SQL-lock injection");assert!(begin.load(Ordering::SeqCst));assert!(resumed.load(Ordering::SeqCst),"receiver never returned from its real BEGIN IMMEDIATE wait");
 assert_eq!(run.result.unwrap().done,usize::from(rid==9));assert_eq!(run.trace.writes.len(),usize::from(rid==9));
 let db=Connection::open_with_flags(run.source.join("diamond_spending.sqlite3"),OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();let mut statement=db.prepare(&format!("SELECT id,identity,role_key,record_json FROM {table} ORDER BY rowid")).unwrap();let retained=statement.query_map([],|row|Ok((row.get::<_,String>(0)?,row.get::<_,String>(1)?,row.get::<_,String>(2)?,row.get::<_,String>(3)?))).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();assert_eq!(retained,expected);assert_eq!(fs::read(from).unwrap(),saved);
}
#[tokio::test]async fn blackshop_r2_real_sql_wait_other_role_boss_and_endless_do_not_block_own_purchase(){for kind in[0,1]{late_native(kind,9).await;}}

#[tokio::test]
async fn blackshop_r2_real_sql_wait_rechecks_actual_source_account_pending_input_and_native_clock(){
 for mutation in[Mutation::Cancel,Mutation::Source,Mutation::Account,Mutation::Packet,Mutation::Clock]{let mut fixture=shop_fixture(cart(),0).await;let wire=clone_peer(&mut fixture);let source=fixture.source.clone();let account=fixture.accounts.clone();let path=source.join("diamond_spending.sqlite3");let hit=Arc::new(AtomicBool::new(false));let first=hit.clone();let after=Arc::new(AtomicBool::new(false));let second=after.clone();let began=Arc::new(Mutex::new(None::<std::time::Instant>));let started=began.clone();let(done,wait)=std::sync::mpsc::channel();
  crate::transport::blackshop_native::set_owner_test_hook("socket-after-lock",Box::new(move|owner|{let row=observe(owner);assert_eq!(row.row.unwrap()["state"],"wire_entered");second.store(true,Ordering::SeqCst);}));
  crate::transport::blackshop_native::set_test_hook("socket-before-lock",Box::new(move|cancel|{let db=Connection::open(&path).unwrap();db.execute_batch("BEGIN EXCLUSIVE").unwrap();*started.lock().unwrap()=Some(std::time::Instant::now());first.store(true,Ordering::SeqCst);
   std::thread::spawn(move||{std::thread::sleep(Duration::from_millis(120));match mutation{
    Mutation::Cancel=>cancel.cancel(),Mutation::Source=>equal_replace(&source.join("task_params.json")),Mutation::Account=>equal_replace(&account),
    Mutation::Packet=>push(&wire,&frame(13420,json!({"type":4,"count":0,"free_count":4,"refresh_time":0}))),Mutation::Clock=>push(&wire,&frame(1199,json!({"time":NOW+86400}))),_=>unreachable!()}
    db.execute_batch("ROLLBACK").unwrap();done.send(()).unwrap();});
  }));
  let run=shop_run(fixture,ShopWorld::new(),ShopFault::None).await;let returned=std::time::Instant::now();wait.recv_timeout(Duration::from_secs(5)).unwrap();assert!(hit.load(Ordering::SeqCst));assert!(returned.duration_since(began.lock().unwrap().unwrap())>=Duration::from_millis(120));
  let result=run.result.unwrap();
  if !after.load(Ordering::SeqCst){
   // Source/account/cancel can be rejected by the original owner/current
   // checks while acquiring the preceding cross-journal lease, before this
   // economic BEGIN's after-hook. Native packet/day faults reach the hook.
   assert!(matches!(mutation,Mutation::Cancel|Mutation::Source|Mutation::Account),"after-lock missing for {mutation:?}");
   assert!(matches!(result.kind,Kind::Failed|Kind::Pending),"{mutation:?}: {}",result.detail);
  }
  assert_eq!(result.done,0,"{mutation:?}");assert!(run.trace.writes.is_empty());assert!(run.trace.partial.is_empty());
  let rows=shop_rows(&run.source.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),1);assert!(matches!(rows[0]["state"].as_str(),Some("not_sent"|"wire_entered")),"{mutation:?}: {}",rows[0]);
 }
}
