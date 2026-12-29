//! Original service creates donors; copied bytes are historical exclusion data.
use super::*;
pub(crate) fn pending_donor(rid:u32)->std::pin::Pin<Box<dyn std::future::Future<Output=(tempfile::TempDir,PathBuf)>>>{Box::pin(async move{
 let mut value=options();value["claim"]=json!(false);value["challenge"]=json!(true);value["max_actions"]=json!(1);
 let run=execute(fixture_alias(value,rid,None,NOW,"secret-economic-alias").await,World::new(rid),Fault::MissingAck).await;
 assert_eq!(run.trace.writes.len(),1);assert_eq!(run.batch.as_ref().unwrap().results[0].done,0);let path=run.source.join("diamond_spending.sqlite3");assert_eq!(rows(&path)[0]["state"],"wire_entered");(run.root,path)
})}
pub(crate) fn copy_native(from:&Path,to:&Path){
 let input=Connection::open_with_flags(from,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();let sql:String=input.query_row("SELECT sql FROM sqlite_master WHERE name='guildsecret_attempts_v1'",[],|r|r.get(0)).unwrap();
 let mut q=input.prepare("SELECT id,identity,role_key,record_json FROM guildsecret_attempts_v1 ORDER BY rowid").unwrap();let records=q.query_map([],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?,r.get::<_,String>(3)?))).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();assert_eq!(records.len(),1);
 let db=Connection::open(to).unwrap();db.execute_batch(&sql).unwrap();for row in records{db.execute("INSERT INTO guildsecret_attempts_v1 VALUES (?,?,?,?)",rusqlite::params![row.0,row.1,row.2,row.3]).unwrap();}
}
