//! Real native attempts create every donor; SQL edits only exercise actual refusal paths.
use super::*;
fn copy_native(from:&Path,to:&Path){
 use rusqlite::OptionalExtension;
 let input=Connection::open_with_flags(from,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();let sql:String=input.query_row("SELECT sql FROM sqlite_master WHERE name='guildsecret_attempts_v1'",[],|row|row.get(0)).unwrap();
 let base:String=input.query_row("SELECT sql FROM sqlite_master WHERE name='entries'",[],|row|row.get(0)).unwrap();assert_eq!(input.query_row::<u64,_,_>("SELECT COUNT(*) FROM entries",[],|row|row.get(0)).unwrap(),0);
 let mut query=input.prepare("SELECT rowid,id,identity,role_key,record_json FROM guildsecret_attempts_v1 ORDER BY rowid").unwrap();let data=query.query_map([],|row|Ok((row.get::<_,i64>(0)?,row.get::<_,String>(1)?,row.get::<_,String>(2)?,row.get::<_,String>(3)?,row.get::<_,String>(4)?))).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();assert!(!data.is_empty());
 let mut output=Connection::open(to).unwrap();let tx=output.transaction().unwrap();let existing:Option<String>=tx.query_row("SELECT sql FROM sqlite_master WHERE name='entries'",[],|row|row.get(0)).optional().unwrap();if let Some(existing)=existing{assert_eq!(existing,base);}else{tx.execute_batch(&base).unwrap();}tx.execute_batch(&sql).unwrap();
 for(rowid,id,identity,role,raw)in data{tx.execute("INSERT INTO guildsecret_attempts_v1(rowid,id,identity,role_key,record_json) VALUES (?,?,?,?,?)",rusqlite::params![rowid,id,identity,role,raw]).unwrap();}tx.commit().unwrap();
}
async fn unknown(rid:u32,open:bool)->Run{
 let mut value=options();value["claim"]=json!(false);value["challenge"]=json!(!open);value["start"]=json!(open);value["boss_id"]=json!(if open{91001}else{0});value["allow_guild_spend"]=json!(open);let mut world=World::new(rid);if open{world.ready();}
 let run=execute(fixture(value,rid,None,NOW).await,world,Fault::MissingAck).await;assert_eq!(run.batch.as_ref().unwrap().results[0].kind,Kind::Pending);assert_eq!(run.trace.writes.len(),1);assert_eq!(rows(&run.source.join("diamond_spending.sqlite3")).len(),1);run
}
#[tokio::test]
async fn guildsecret_different_role_unknown_allows_real_sweep_while_original_row_stays_exact(){
 let donor=unknown(9,false).await;let source=donor.source.join("diamond_spending.sqlite3");let original=rows(&source);let bytes=fs::read(&source).unwrap();
 let mut value=options();value["claim"]=json!(false);value["challenge"]=json!(true);value["max_actions"]=json!(1);let f=fixture(value,7,None,NOW).await;let path=f.source.join("diamond_spending.sqlite3");copy_native(&source,&path);
 let run=execute(f,World::new(7),Fault::None).await;assert_eq!(run.batch.as_ref().unwrap().results[0].done,1);assert_eq!(run.trace.writes.len(),1);
 let records=rows(&path);assert_eq!(records.len(),2);assert_eq!(records[0],original[0]);assert_eq!(records[1]["state"],"complete");assert_eq!(fs::read(source).unwrap(),bytes);
}
#[tokio::test]
async fn guildsecret_same_guild_open_unknown_blocks_other_role_shared_resource_action_without_touching_row(){
 let donor=unknown(9,true).await;let source=donor.source.join("diamond_spending.sqlite3");let original=rows(&source);
 let mut value=options();value["claim"]=json!(false);value["start"]=json!(true);value["boss_id"]=json!(91001);value["allow_guild_spend"]=json!(true);let f=fixture(value,7,None,NOW).await;let path=f.source.join("diamond_spending.sqlite3");copy_native(&source,&path);let mut world=World::new(7);world.ready();
 let run=execute(f,world,Fault::None).await;assert_eq!(run.batch.as_ref().unwrap().results[0].done,0);assert!(run.trace.writes.is_empty());assert_eq!(rows(&path),original);
}
#[tokio::test]
async fn guildsecret_actual_confirmed_prefix_precedes_late_foreign_same_role_unknown_and_stops_next_action(){
 let mut world=World::new(7);world.state["hp"]=json!(0);let f=fixture(options(),7,None,NOW).await;let path=f.source.join("diamond_spending.sqlite3");
 // Retain a genuine pending same-role donor in another current native domain,
 // installed only after the first actual complete COMMIT has returned.
 let(other_root,other)=super::super::bossrealm_native_tests::current_combination::pending_donor(7).await;
 let destination=path.clone();crate::transport::guildsecret_native::set_commit_fixture("complete",Box::new(move||{
  super::super::endless2_native_tests::current_combination::copy_native(&other,&destination,"bossrealm_attempts_v1");
 }));
 let run=execute(f,world,Fault::None).await;assert_eq!(run.batch.as_ref().unwrap().results[0].kind,Kind::Pending);assert_eq!(run.batch.as_ref().unwrap().results[0].done,1);assert_eq!(run.trace.writes.len(),1);assert_eq!(rows(&path)[0]["state"],"complete");assert!(run.settings.guildboss_replacement_guard().is_err());
 drop(other_root);
}
#[tokio::test]
async fn guildsecret_same_immediate_socket_wait_rechecks_cancellation_and_same_byte_source_after_lock(){
 for replace in[false,true]{let mut value=options();value["claim"]=json!(false);value["challenge"]=json!(true);let f=fixture(value,7,None,NOW).await;let path=f.source.join("diamond_spending.sqlite3");let params=f.source.join("task_params.json");let(done,wait)=std::sync::mpsc::channel();
  let _busy_reset=crate::transport::helper_current_sql_fixture::Reset;let(busy_done,busy_wait)=std::sync::mpsc::channel();
  crate::transport::guildsecret_native::set_test_hook("before-socket-enter",Box::new(move|cancel|{let(proof,hook)=crate::transport::helper_current_sql_fixture::busy_rollback(Box::new(move|_|{if replace{equal_replace(&params);}else{cancel.cancel();}done.send(()).unwrap();}));hook(&path);busy_done.send(proof).unwrap();}));
  let run=execute(f,World::new(7),Fault::None).await;busy_wait.recv_timeout(Duration::from_secs(5)).unwrap().finish();wait.recv_timeout(Duration::from_secs(5)).unwrap();assert_eq!(run.batch.as_ref().unwrap().results[0].done,0);assert!(run.trace.writes.is_empty());assert!(run.trace.controls.is_empty());
 }
}
#[tokio::test]
async fn guildsecret_canonical_schema_and_original_row_identity_tampering_never_grant_replay(){
 for sql in["CREATE TABLE guildsecret_attempts_v1(id TEXT)","CREATE TABLE guildsecret_attempts_v1 (id TEXT PRIMARY KEY,identity TEXT NOT NULL,role_key TEXT NOT NULL,record_json TEXT NOT NULL);CREATE INDEX unexpected ON guildsecret_attempts_v1(identity)"]{
  let mut value=options();value["claim"]=json!(false);value["challenge"]=json!(true);let f=fixture(value,7,None,NOW).await;Connection::open(f.source.join("diamond_spending.sqlite3")).unwrap().execute_batch(sql).unwrap();let run=execute(f,World::new(7),Fault::None).await;assert_eq!(run.batch.as_ref().unwrap().results[0].done,0);assert!(run.trace.writes.is_empty());}
 let donor=unknown(7,false).await;let path=donor.source.join("diamond_spending.sqlite3");let row=rows(&path)[0].clone();let db=Connection::open(&path).unwrap();db.execute("UPDATE guildsecret_attempts_v1 SET identity=?",["f".repeat(64)]).unwrap();drop(db);
 let alias=crate::spending::identity("new-alias","gjx",7,"ns_300").unwrap();assert!(crate::economic::Journal::for_role(&path,&alias,7,"ns_300").unwrap().guildsecret_pending().is_err());assert_eq!(rows(&path)[0],row);
}
#[tokio::test]
async fn guildsecret_generic_actor_without_original_saved_owner_refuses_all_four_mutations_and_buy(){
 let(session,mut actor,mut peer,_,_)=crate::transport::close_diagnostic_tests::seeded_actor274(7,NOW).await;actor.heartbeat_interval=Duration::from_secs(600);
 for(command,values)in[(26801,json!({"boss_id":91001})),(26802,json!({"boss_id":91001,"formation_type":11,"pos_info":[{"pos":1,"id":1}],"hallows_id":0})),(26804,json!({"boss_id":91001,"number":1})),(26805,json!({"boss_id":91001})),(26803,json!({"boss_id":91001}))]{
  let body=Codec::bundled().unwrap().encode(command,&values).unwrap();assert_eq!(actor.send(command,&body).await.unwrap_err().cause,Cause::ScopeChanged);}
 let mut byte=[0;1];assert!(tokio::time::timeout(Duration::from_millis(20),peer.read(&mut byte)).await.is_err());drop(session);
}
