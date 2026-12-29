//! Test-only observation of the actual final free SQL connection and result.
//! It reads existing rows; it cannot create a receipt, permit or native fact.
use super::*;
use rusqlite::types::Value as SqlValue;
pub(crate) struct Observation {
    pub(crate) kind:&'static str,pub(crate) owner_id:String,pub(crate) identity:String,
    pub(crate) action:String,pub(crate) cycle:String,pub(crate) day:i64,pub(crate) before:String,
    pub(crate) canonical:Vec<SqlValue>,pub(crate) rejection:Option<String>,
}
type Hook=(&'static str,Box<dyn FnOnce(Observation)>);
thread_local!{static HOOK:std::cell::RefCell<Option<Hook>>=const{std::cell::RefCell::new(None)};}
pub(crate) fn set(kind:&'static str,hook:Box<dyn FnOnce(Observation)>){HOOK.with(|s|assert!(s.borrow_mut().replace((kind,hook)).is_none()));}
pub(crate) fn row(db:&Connection,id:&str)->Vec<SqlValue>{
    let mut statement=db.prepare("SELECT rowid,* FROM free_reward_receipts WHERE id=?").unwrap();let count=statement.column_count();
    statement.query_row([id],|r|(0..count).map(|i|r.get(i)).collect::<rusqlite::Result<Vec<SqlValue>>>()).unwrap()
}
#[allow(clippy::too_many_arguments)]
pub(crate) fn observe(kind:&'static str,db:&Connection,id:&str,identity:&str,action:&FreeAction,cycle:&str,day:i64,before:&str,rejection:Option<&str>){
    let hook=HOOK.with(|s|{let mut held=s.borrow_mut();if held.as_ref().is_some_and(|(k,_)|*k==kind){held.take()}else{None}});
    let Some((_,hook))=hook else{return;};let action=action.key().unwrap();assert!(!db.is_autocommit(),"the original BEGIN IMMEDIATE must have succeeded");
    let actual:(String,String,String,i64,String,String,Option<String>)=db.query_row("SELECT identity,action,cycle,day,before_json,state,after_json FROM free_reward_receipts WHERE id=?",[id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?,r.get(6)?))).unwrap();
    assert_eq!(actual,(identity.into(),action.clone(),cycle.into(),day,before.into(),"attempted".into(),None),"actual original owner/canonical attempted row differs");
    hook(Observation{kind,owner_id:id.into(),identity:identity.into(),action:action.into(),cycle:cycle.into(),day,before:before.into(),canonical:row(db,id),rejection:rejection.map(str::to_owned)});
}
pub(crate) struct Reset;
impl Drop for Reset{fn drop(&mut self){HOOK.with(|s|{s.borrow_mut().take();});}}
