//! Fixed protected-Store reward journal; no create/repair/settlement authority.
use super::*;
use crate::settings::daily_complete::FreeJournalCustody;
pub(crate) struct Fence{custody:FreeJournalCustody,db:Option<Connection>}
fn compact(sql:&str)->String{sql.chars().filter(|c|!c.is_ascii_whitespace()).flat_map(char::to_lowercase).collect::<String>().trim_end_matches(';').to_owned()}
fn table(db:&Connection)->Result<bool,String>{
    let values=db.prepare("SELECT name,type,sql FROM sqlite_master WHERE lower(name) IN ('free_reward_receipts','free_reward_identity_task') OR (lower(tbl_name)='free_reward_receipts' AND type='trigger')").map_err(|_|error())?
        .query_map([],|row|Ok((row.get::<_,String>(0)?,row.get::<_,String>(1)?,row.get::<_,Option<String>>(2)?))).map_err(|_|error())?.collect::<rusqlite::Result<Vec<_>>>().map_err(|_|error())?;
    if values.is_empty(){return Ok(false);}
    let declaration="CREATE TABLE free_reward_receipts (id TEXT PRIMARY KEY, identity TEXT NOT NULL, task TEXT NOT NULL, action TEXT NOT NULL, cycle TEXT NOT NULL, day INTEGER NOT NULL, state TEXT NOT NULL, before_json TEXT NOT NULL, after_json TEXT, created INTEGER NOT NULL, updated INTEGER NOT NULL)";
    let expected=std::collections::BTreeSet::from([("free_reward_receipts".to_owned(),"table".to_owned(),compact(declaration)),("free_reward_identity_task".into(),"index".into(),compact("CREATE INDEX free_reward_identity_task ON free_reward_receipts(identity,task)"))]);
    let actual=values.into_iter().map(|(name,kind,sql)|(name,kind,compact(sql.as_deref().unwrap_or("")))).collect::<std::collections::BTreeSet<_>>();
    if actual!=expected{return Err("Original free journal schema/index/trigger changed; nothing repaired".into());}
    let indices=db.prepare("PRAGMA index_list(free_reward_receipts)").map_err(|_|error())?.query_map([],|row|Ok((row.get::<_,String>(1)?,row.get::<_,u32>(2)?,row.get::<_,String>(3)?,row.get::<_,u32>(4)?))).map_err(|_|error())?.collect::<rusqlite::Result<std::collections::BTreeSet<_>>>().map_err(|_|error())?;
    if indices!=std::collections::BTreeSet::from([("sqlite_autoindex_free_reward_receipts_1".into(),1,"pk".into(),0),("free_reward_identity_task".into(),0,"c".into(),0)]){return Err(error());}
    let hidden=db.prepare("PRAGMA table_xinfo(free_reward_receipts)").map_err(|_|error())?.query_map([],|row|row.get::<_,u32>(6)).map_err(|_|error())?.collect::<rusqlite::Result<Vec<_>>>().map_err(|_|error())?;
    if hidden.len()!=11||hidden.iter().any(|n|*n!=0){return Err(error());}Ok(true)
}
fn rows(db:&Connection)->Result<(),String>{rows_mode(db,false)}
pub(super) fn validate_transfer(db:&Connection)->Result<(),String>{rows_mode(db,true)}
fn rows_mode(db:&Connection,allow_pending:bool)->Result<(),String>{
    if table(db)?{
        Journal::validate_composite_schema(db)?;
        let mut query=db.prepare("SELECT id,identity,task,action,cycle,day,state,before_json,after_json,created,updated FROM free_reward_receipts ORDER BY rowid").map_err(|_|error())?;
        let mut values=query.query([]).map_err(|_|error())?;let mut identities=std::collections::BTreeSet::new();let mut count=0usize;let mut pending=false;
        while let Some(row)=values.next().map_err(|_|error())?{
            count+=1;if count>100000{return Err(error());}
            let id:String=row.get(0).map_err(|_|error())?;let identity:String=row.get(1).map_err(|_|error())?;let task:String=row.get(2).map_err(|_|error())?;let action:String=row.get(3).map_err(|_|error())?;
            let cycle:String=row.get(4).map_err(|_|error())?;let day:i64=row.get(5).map_err(|_|error())?;let state:String=row.get(6).map_err(|_|error())?;let before:String=row.get(7).map_err(|_|error())?;let after:Option<String>=row.get(8).map_err(|_|error())?;let created:i64=row.get(9).map_err(|_|error())?;let updated:i64=row.get(10).map_err(|_|error())?;
            let parsed:FreeAction=serde_json::from_str(&action).map_err(|_|error())?;
            if id.len()!=32||!id.bytes().all(|b|b.is_ascii_digit()||(b'a'..=b'f').contains(&b))||!identity_valid(&identity)||parsed.task()!=task||parsed.key()?!=action||cycle.is_empty()||cycle.len()>256||cycle.chars().any(char::is_control)||!(18518..=47482).contains(&day)||created<=0||updated<created||!["reserved","attempted","confirmed","not_sent","rejected"].contains(&state.as_str())||(["reserved","attempted"].contains(&state.as_str())!=after.is_none()){return Err(error());}
            let original_before:Value=serde_json::from_str(&before).map_err(|_|error())?;
            if proof(&original_before)?!=before{return Err(error());}
            crate::migration_lineage::with_record(db,&before,||ordinary::verify_origin(&id,&identity,&parsed,&cycle,day,&original_before),|e|e)?;
            if let Some(after)=after{if proof(&serde_json::from_str::<Value>(&after).map_err(|_|error())?)?!=after{return Err(error());}}
            pending|=["reserved","attempted"].contains(&state.as_str());identities.insert(identity);
        }
        drop(values);drop(query);for identity in identities{Journal::validate_result_history_rows(db,&identity)?;}
        if pending&&!allow_pending{return Err("Original reward pending blocks source switch/update without day or account-alias exemptions".into());}
    }
    if allow_pending{dispatch_claim::validate_transfer(db)}else{dispatch_claim::replacement_clear(db)}
}
impl Fence{
    pub(crate) fn capture(path:&Path)->Result<Self,String>{
        let custody=FreeJournalCustody::capture(path)?;
        let db=if custody.existed_originally(){let db=Connection::open_with_flags(path,rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE).map_err(|_|error())?;db.busy_timeout(Duration::from_secs(5)).map_err(|_|error())?;db.execute_batch("BEGIN IMMEDIATE").map_err(|_|error())?;Some(db)}else{None};
        let value=Self{custody,db};value.current()?;Ok(value)
    }
    pub(crate) fn current(&self)->Result<(),String>{self.custody.current()?;if let Some(db)=&self.db{rows(db)?;}self.custody.current()}
    pub(crate) fn recheck(&self)->Result<(),String>{self.current()}
    pub(crate) fn physical_identity(&self)->Result<Value,String>{self.current()?;let value=self.custody.physical_identity()?;self.current()?;Ok(value)}
}
impl Drop for Fence{fn drop(&mut self){if let Some(db)=&self.db{let _=db.execute_batch("ROLLBACK");}}}

#[cfg(all(test,windows))]
mod tests{
    use super::*;
    #[test]
    fn replacement_accepts_original_confirmed_idle_fractional_seconds_without_rewriting_or_accepting_changed_json() {
        let root=tempfile::tempdir().unwrap();
        let path=root.path().join("free-rewards-v1.sqlite3");
        let pool=json!({"hook_time":600,"list":[{"bid":5,"num":100}]});
        let before=json!({"pool":pool,"expectedRewards":{"5":100}});
        let after=json!({"before":before,"preflight":{"pool":pool,"expectedRewards":{"5":100}},
            "after":{"hook_time":1,"list":[]},"ack":{"code":1,"msg":""},"poolResetConfirmed":true,
            "elapsedSeconds":std::time::Duration::from_nanos(1_797_324_700).as_secs_f64()});
        crate::free_rewards::validate_idle_terminal_raw(&before,&after).unwrap();
        let raw=proof(&after).unwrap();
        assert!(raw.contains("\"elapsedSeconds\":1.7973246999999999"),"{raw}");
        let journal=Journal::new(&path);
        let permit=journal.reserve(&"a".repeat(64),FreeAction::IdleReward,"fixture-original",1793621880,&before).unwrap();
        let id=permit.id.clone();
        // Seed an already-confirmed historical row, as stored by the old writer.
        let db=Connection::open(&path).unwrap();
        assert_eq!(db.execute("UPDATE free_reward_receipts SET state='confirmed',after_json=? WHERE id=?",params![&raw,&id]).unwrap(),1);
        drop(db);
        let original=std::fs::read(&path).unwrap();
        let fence=Fence::capture(&path).unwrap();
        fence.current().unwrap();drop(fence);
        assert_eq!(std::fs::read(&path).unwrap(),original);
        let db=Connection::open(&path).unwrap();
        assert_eq!(db.query_row("SELECT after_json FROM free_reward_receipts WHERE id=?",[&id],|r|r.get::<_,String>(0)).unwrap(),raw);
        db.execute("UPDATE free_reward_receipts SET after_json=after_json||' ' WHERE id=?",[&id]).unwrap();
        drop(db);
        let changed=std::fs::read(&path).unwrap();
        assert!(Fence::capture(&path).is_err());
        assert_eq!(std::fs::read(&path).unwrap(),changed);
    }
    #[test]
    fn joint_reward_replacement_keeps_absence_and_completed_rows_without_repairing_schema(){
        let root=tempfile::tempdir().unwrap();let path=root.path().join("free-rewards-v1.sqlite3");
        let absent=Fence::capture(&path).unwrap();absent.current().unwrap();assert!(!path.exists());
        std::fs::write(&path,[]).unwrap();assert!(absent.current().is_err());drop(absent);std::fs::remove_file(&path).unwrap();
        let journal=Journal::new(&path);let identity="a".repeat(64);let mut permit=journal.reserve(&identity,FreeAction::DailyGift,"original",1793621880,&json!({"status":0})).unwrap();permit.cancel_unsent().unwrap();drop(permit);
        let before=std::fs::read(&path).unwrap();{let fence=Fence::capture(&path).unwrap();fence.current().unwrap();}assert_eq!(std::fs::read(&path).unwrap(),before);
        let db=Connection::open(&path).unwrap();db.execute_batch("DROP INDEX free_reward_identity_task").unwrap();drop(db);let changed=std::fs::read(&path).unwrap();assert!(Fence::capture(&path).is_err());assert_eq!(std::fs::read(path).unwrap(),changed);
    }
}
