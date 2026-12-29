//! Read-only test observation of the original native final-SQL Connection.
use rusqlite::{Connection,types::Value};
pub(crate) struct Observation {pub(crate) kind:&'static str,pub(crate) canonical:Vec<Value>,pub(crate) rejection:Option<String>}
type Hook=(&'static str,Box<dyn FnOnce(Observation)>);
thread_local!{static HOOK:std::cell::RefCell<Option<Hook>>=const{std::cell::RefCell::new(None)};}
pub(crate) fn set(kind:&'static str,hook:Box<dyn FnOnce(Observation)>){HOOK.with(|held|assert!(held.borrow_mut().replace((kind,hook)).is_none()));}
pub(crate) fn observe(kind:&'static str,db:&Connection,table:&str,id:&str,result:&Result<(),super::Error>){
    let hook=HOOK.with(|held|{let mut held=held.borrow_mut();if held.as_ref().is_some_and(|(expected,_)|*expected==kind){held.take()}else{None}});
    let Some((_,hook))=hook else{return;};
    assert!(!db.is_autocommit());assert!(matches!(table,"helper_attempts_v1"|"blackshop_attempts_v1"));
    let canonical=db.query_row(&format!("SELECT rowid,id,identity,role_key,record_json FROM {table} WHERE id=?"),[id],|row|(0..5).map(|column|row.get(column)).collect::<rusqlite::Result<Vec<Value>>>()).unwrap();
    hook(Observation{kind,canonical,rejection:result.as_ref().err().map(ToString::to_string)});
}
pub(crate) struct Reset;
impl Drop for Reset{fn drop(&mut self){HOOK.with(|held|{held.borrow_mut().take();});}}
