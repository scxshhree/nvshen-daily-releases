//! Full canonical free history on this same held attached Connection.
use super::*;
impl Journal{
 /// No free own-row exemption exists for a interstellar sender. Decode and
 /// validate every original row before filtering the exact alias/RID digest set.
 pub(crate) fn interstellar_attached_clear(db:&Connection,identities:&std::collections::BTreeSet<String>)->Result<(),crate::economic::Error>{
  use crate::economic::Error as E;
  if db.is_autocommit()||identities.is_empty()||identities.iter().any(|identity|!identity_valid(identity)){return Err(E::Proof);}
  attached_schema(db).map_err(|_|E::Storage)?;
  let mut query=db.prepare("SELECT id,identity,task,action,cycle,day,state,before_json,after_json,created,updated FROM interstellar_receipts.free_reward_receipts ORDER BY rowid").map_err(|_|E::Storage)?;
  let mut rows=query.query([]).map_err(|_|E::Storage)?;let mut ids=std::collections::BTreeSet::new();let mut pending=false;let mut count=0usize;
  while let Some(row)=rows.next().map_err(|_|E::Storage)?{
   count+=1;if count>100000{return Err(E::Storage);}
   let id:String=row.get(0).map_err(|_|E::Storage)?;let identity:String=row.get(1).map_err(|_|E::Storage)?;let task:String=row.get(2).map_err(|_|E::Storage)?;
   let raw:String=row.get(3).map_err(|_|E::Storage)?;let action:FreeAction=serde_json::from_str(&raw).map_err(|_|E::Storage)?;
   let cycle:String=row.get(4).map_err(|_|E::Storage)?;let day:i64=row.get(5).map_err(|_|E::Storage)?;let state:String=row.get(6).map_err(|_|E::Storage)?;
   let before_raw:String=row.get(7).map_err(|_|E::Storage)?;let before:Value=serde_json::from_str(&before_raw).map_err(|_|E::Storage)?;let after:Option<String>=row.get(8).map_err(|_|E::Storage)?;
   let _created:i64=row.get(9).map_err(|_|E::Storage)?;let _updated:i64=row.get(10).map_err(|_|E::Storage)?;
   if !identity_valid(&identity)||!ids.insert(id.clone())||uuid::Uuid::parse_str(&id).map_or(true,|value|value.is_nil()||value.simple().to_string()!=id)
    ||action.key().map_err(|_|E::Storage)?!=raw||action.task()!=task||action.values().is_err()||proof(&before).map_err(|_|E::Storage)?!=before_raw
    ||cycle.is_empty()||cycle.len()>256||cycle.chars().any(char::is_control)||!(18518..=47482).contains(&day)
    ||!matches!(state.as_str(),"reserved"|"attempted"|"confirmed"|"not_sent"|"rejected")
    ||matches!(state.as_str(),"reserved"|"attempted")&&after.is_some()||matches!(state.as_str(),"confirmed"|"not_sent"|"rejected")&&after.is_none(){return Err(E::Storage);}
   ordinary::verify_origin(&id,&identity,&action,&cycle,day,&before).map_err(|_|E::Storage)?;
   if let Some(raw)=after{let value:Value=serde_json::from_str(&raw).map_err(|_|E::Storage)?;if proof(&value).map_err(|_|E::Storage)?!=raw{return Err(E::Storage);}}
   pending|=identities.contains(&identity)&&matches!(state.as_str(),"reserved"|"attempted");
  }
  if pending{return Err(E::Pending);}Ok(())
 }
}
fn attached_schema(db:&Connection)->Result<(),String>{
 let normalize=|sql:&str|sql.split_whitespace().collect::<String>().to_ascii_uppercase().replace("IFNOTEXISTS","");
 let objects=db.prepare("SELECT name,type,sql FROM interstellar_receipts.sqlite_master WHERE name='free_reward_receipts' COLLATE NOCASE").map_err(|_|error())?
  .query_map([],|row|Ok((row.get::<_,String>(0)?,row.get::<_,String>(1)?,row.get::<_,String>(2)?))).map_err(|_|error())?.collect::<rusqlite::Result<Vec<_>>>().map_err(|_|error())?;
 const TABLE:&str="CREATE TABLE free_reward_receipts (id TEXT PRIMARY KEY, identity TEXT NOT NULL, task TEXT NOT NULL, action TEXT NOT NULL,cycle TEXT NOT NULL, day INTEGER NOT NULL, state TEXT NOT NULL, before_json TEXT NOT NULL,after_json TEXT, created INTEGER NOT NULL, updated INTEGER NOT NULL)";
 if objects.len()!=1||objects[0].0!="free_reward_receipts"||objects[0].1!="table"||normalize(&objects[0].2)!=normalize(TABLE){return Err(error());}
 let triggers:u32=db.query_row("SELECT COUNT(*) FROM interstellar_receipts.sqlite_master WHERE type='trigger' AND tbl_name='free_reward_receipts'",[],|r|r.get(0)).map_err(|_|error())?;
 let indexes=db.prepare("PRAGMA interstellar_receipts.index_list(free_reward_receipts)").map_err(|_|error())?.query_map([],|r|Ok((r.get::<_,String>(1)?,r.get::<_,bool>(2)?,r.get::<_,String>(3)?,r.get::<_,bool>(4)?))).map_err(|_|error())?.collect::<rusqlite::Result<Vec<_>>>().map_err(|_|error())?;
 let expected=[("sqlite_autoindex_free_reward_receipts_1".into(),true,"pk".into(),false),("free_reward_identity_task".into(),false,"c".into(),false)];
 if triggers!=0||indexes.len()!=expected.len()||expected.iter().any(|row|!indexes.contains(row)){return Err(error());}
 let sql:String=db.query_row("SELECT sql FROM interstellar_receipts.sqlite_master WHERE type='index' AND name='free_reward_identity_task'",[],|r|r.get(0)).map_err(|_|error())?;
 if normalize(&sql)!=normalize("CREATE INDEX free_reward_identity_task ON free_reward_receipts(identity,task)"){return Err(error());}Ok(())
}
