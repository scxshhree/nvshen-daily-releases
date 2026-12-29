//! Test-only bridges: every donor comes from its original real saved producer.
use super::*;

#[inline(never)]
fn named_fixture<'a>(params: Value, rid: u32, account: &'a str, name: &'a str)
    -> std::pin::Pin<Box<dyn std::future::Future<Output = Fixture> + 'a>>
{
    Box::pin(fixture_as_named(params, rid, NOW, None, account, name))
}

fn actual_free_rows(path:&Path)->Vec<Vec<rusqlite::types::Value>>{
 let db=Connection::open_with_flags(path,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();let mut q=db.prepare("SELECT * FROM free_reward_receipts ORDER BY rowid").unwrap();
 let rows=q.query_map([],|r|(0..11).map(|i|r.get(i)).collect::<rusqlite::Result<Vec<_>>>()).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();rows
}
pub(crate) async fn pending_donor(rid:u32,composite:bool)->(tempfile::TempDir,PathBuf){pending_donor_named(rid,composite,"legacy").await}
pub(crate) async fn pending_donor_named(rid:u32,composite:bool,name:&str)->(tempfile::TempDir,PathBuf){
 let f=named_fixture(params(if composite{"generic"}else{"none"},false),rid,"recruit71",name).await;
 if name!="legacy"{super::super::guildsecret_native_tests::revision3::assert_imported_canonical(&f.settings,&f.source);}
 let run=if composite{public(f,World::new("generic",rid,NOW),Fault::MissingAck).await}else{revision2::ordinary(f,"sign",World::new("generic",rid,NOW),Fault::MissingAck).await};
 assert_eq!(run.trace.writes.len(),1);let rows=actual_free_rows(&run.free);assert_eq!(rows.len(),1);assert_eq!(rows[0][6],rusqlite::types::Value::Text("attempted".into()));
 (run.root,run.free)
}
pub(crate) fn copy_free(from:&Path,to:&Path,include_rows:bool){
 let input=Connection::open_with_flags(from,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();let schema:String=input.query_row("SELECT sql FROM sqlite_master WHERE name='free_reward_receipts'",[],|r|r.get(0)).unwrap();
 let index:String=input.query_row("SELECT sql FROM sqlite_master WHERE name='free_reward_identity_task'",[],|r|r.get(0)).unwrap();let output=Connection::open(to).unwrap();
 let exists:bool=output.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='free_reward_receipts')",[],|r|r.get(0)).unwrap();if !exists{output.execute_batch(&schema).unwrap();output.execute_batch(&index).unwrap();}
 if include_rows{for row in actual_free_rows(from){output.execute("INSERT INTO free_reward_receipts VALUES (?,?,?,?,?,?,?,?,?,?,?)",rusqlite::params_from_iter(row.iter())).unwrap();}}
}
pub(crate) fn insert_free_on_connection(input:&Path,output:&Connection){for row in actual_free_rows(input){output.execute("INSERT INTO free_reward_receipts VALUES (?,?,?,?,?,?,?,?,?,?,?)",rusqlite::params_from_iter(row.iter())).unwrap();}}
fn economic_rows(path:&Path)->Vec<(String,String,String,String)>{
 let db=Connection::open_with_flags(path,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();let mut q=db.prepare("SELECT id,identity,role_key,record_json FROM guildsecret_attempts_v1 ORDER BY rowid").unwrap();
 let result=q.query_map([],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();result
}
fn economic_shape(input:&Path,output:&Path){
 let db=Connection::open_with_flags(input,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();let target=Connection::open(output).unwrap();
 for table in["entries","guildsecret_attempts_v1"]{let schema:String=db.query_row("SELECT sql FROM sqlite_master WHERE name=?",[table],|r|r.get(0)).unwrap();target.execute_batch(&schema).unwrap();}
 assert_eq!(db.query_row::<u64,_,_>("SELECT COUNT(*) FROM entries",[],|r|r.get(0)).unwrap(),0);
}
fn insert_economic(input:&Path,output:&Connection){for row in economic_rows(input){output.execute("INSERT INTO guildsecret_attempts_v1 VALUES (?,?,?,?)",rusqlite::params![row.0,row.1,row.2,row.3]).unwrap();}}
pub(crate) async fn receive_guildsecret(donor:&Path,donor_rid:u32,composite:bool,late:bool){receive_guildsecret_named(donor,donor_rid,composite,late,"legacy").await}
pub(crate) async fn receive_guildsecret_named(donor:&Path,donor_rid:u32,composite:bool,late:bool,name:&str){
 let f=named_fixture(params(if composite{"generic"}else{"none"},false),7,"free-cross-alias",name).await;
 if name!="legacy"{super::super::guildsecret_native_tests::revision3::assert_imported_canonical(&f.settings,&f.source);}
 let destination=f.source.join("diamond_spending.sqlite3");economic_shape(donor,&destination);let original=economic_rows(donor);
 let _busy_reset=crate::transport::helper_current_sql_fixture::Reset;
 let done=if late{
  let source=donor.to_owned();let target=destination.clone();let(proof,hook)=crate::transport::helper_current_sql_fixture::busy_delayed_with(Vec::new(),Box::new(move|db|insert_economic(&source,db)));
  if composite{test_hooks::set("before-sql",Box::new(move|_|hook(&target)));}
  else{crate::receipts::ordinary::set_test_hook("ordinary-before-sql",Box::new(move|_|hook(&target)));}Some(proof)
 }else{let db=Connection::open(&destination).unwrap();insert_economic(donor,&db);None};
 let run=if composite{public(f,World::new("generic",7,NOW),Fault::None).await}else{revision2::ordinary(f,"sign",World::new("generic",7,NOW),Fault::None).await};
 if let Some(proof)=done{proof.finish();}
 if donor_rid==7{assert_eq!(run.batch.as_ref().unwrap().results[0].done,0);assert!(run.trace.writes.is_empty());assert!(rows(&run.free).iter().all(|(_,state,_)|state!="confirmed"));}
 else{assert_eq!(run.batch.as_ref().unwrap().results[0].done,1);assert_eq!(run.trace.writes.len(),1);assert!(rows(&run.free).iter().all(|(_,state,_)|state=="confirmed"));}
 assert_eq!(economic_rows(&destination),original);assert_eq!(economic_rows(donor),original);
}
pub(crate) async fn receive_corrupt_guildsecret(donor:&Path,composite:bool,sql:Option<&str>){
 let f=named_fixture(params(if composite{"generic"}else{"none"},false),7,"free-cross-alias","legacy").await;let destination=f.source.join("diamond_spending.sqlite3");
 economic_shape(donor,&destination);let db=Connection::open(&destination).unwrap();insert_economic(donor,&db);if let Some(sql)=sql{db.execute_batch(sql).unwrap();}drop(db);
 if sql.is_none(){let target=destination.clone();if composite{test_hooks::set("before-sql",Box::new(move|_|equal_replace(&target)));}else{crate::receipts::ordinary::set_test_hook("ordinary-before-sql",Box::new(move|_|equal_replace(&target)));}}
 let run=if composite{public(f,World::new("generic",7,NOW),Fault::None).await}else{revision2::ordinary(f,"sign",World::new("generic",7,NOW),Fault::None).await};
 assert!(run.trace.writes.is_empty());assert_eq!(run.batch.as_ref().unwrap().results[0].done,0);assert!(rows(&run.free).iter().all(|(_,state,_)|state!="confirmed"));
}
pub(crate) async fn partial_while_economic_locked(donor:&Path,composite:bool){
 let f=named_fixture(params(if composite{"generic"}else{"none"},false),7,"free-cross-alias","legacy").await;let destination=f.source.join("diamond_spending.sqlite3");
 economic_shape(donor,&destination);let db=Connection::open(&destination).unwrap();insert_economic(donor,&db);drop(db);let original=economic_rows(&destination);let target=destination.clone();
 let check=move||{let db=Connection::open(target).unwrap();db.busy_timeout(Duration::ZERO).unwrap();let error=db.execute("UPDATE guildsecret_attempts_v1 SET identity=identity WHERE 0",[]).unwrap_err();assert!(matches!(error.sqlite_error_code(),Some(rusqlite::ErrorCode::DatabaseBusy|rusqlite::ErrorCode::DatabaseLocked)));};
 if composite{test_hooks::set("before-socket",Box::new(move|_|check()));test_hooks::partial_next();}else{crate::receipts::ordinary::partial_next(14101,Box::new(check));}
 let mut world=World::new("generic",7,NOW);if !composite{world.expected_empty_partial=Some(14101);}
 let run=if composite{public(f,world,Fault::None).await}else{revision2::ordinary(f,"sign",world,Fault::None).await};
 assert_eq!(run.trace.partial,vec![if composite{16604}else{14101}],"original partial socket result: {:?}",run.batch);assert!(run.trace.writes.is_empty());assert_eq!(run.batch.as_ref().unwrap().results[0].done,0);assert!(rows(&run.free).iter().any(|(_,state,_)|state=="attempted"));assert_eq!(economic_rows(&destination),original);
}

pub(crate) async fn reject_foreign_first_economic(donor:&Path,composite:bool){
 let f=named_fixture(params(if composite{"generic"}else{"none"},false),7,"free-cross-alias","原始 来源 % 空格").await;
 let destination=f.source.join("diamond_spending.sqlite3");assert!(!destination.exists());let input=donor.to_owned();let target=destination.clone();
 if composite{test_hooks::set("before-sql",Box::new(move|_|{economic_shape(&input,&target);let db=Connection::open(target).unwrap();insert_economic(&input,&db);}));}
 else{crate::receipts::ordinary::set_test_hook("ordinary-before-sql",Box::new(move|_|{economic_shape(&input,&target);let db=Connection::open(target).unwrap();insert_economic(&input,&db);}));}
 let run=if composite{public(f,World::new("generic",7,NOW),Fault::None).await}else{revision2::ordinary(f,"sign",World::new("generic",7,NOW),Fault::None).await};
 assert!(destination.is_file());assert!(run.trace.writes.is_empty());assert_eq!(run.batch.as_ref().unwrap().results[0].done,0);assert!(rows(&run.free).iter().all(|(_,state,_)|state!="confirmed"));
}
pub(crate) async fn reject_named_economic_replacement(donor:&Path,composite:bool){
 let f=named_fixture(params(if composite{"generic"}else{"none"},false),7,"free-cross-alias","原始 来源 % 空格").await;
 super::super::guildsecret_native_tests::revision3::assert_imported_canonical(&f.settings,&f.source);
 let destination=f.source.join("diamond_spending.sqlite3");economic_shape(donor,&destination);let db=Connection::open(&destination).unwrap();insert_economic(donor,&db);drop(db);let target=destination.clone();
 if composite{test_hooks::set("before-sql",Box::new(move|_|equal_replace(&target)));}else{crate::receipts::ordinary::set_test_hook("ordinary-before-sql",Box::new(move|_|equal_replace(&target)));}
 let run=if composite{public(f,World::new("generic",7,NOW),Fault::None).await}else{revision2::ordinary(f,"sign",World::new("generic",7,NOW),Fault::None).await};
 assert!(run.trace.writes.is_empty());assert_eq!(run.batch.as_ref().unwrap().results[0].done,0);
}
