//! Tests observe actual SQLite busy on the final production Connection.
//! This module is compiled only under cfg(all(test, windows)).
use rusqlite::Connection;
use std::{path::PathBuf,time::{Duration,Instant},cell::RefCell};
type BusyAction=Box<dyn FnOnce(Duration)>;
type BusyStart=Box<dyn FnOnce(&Connection)->BusyAction>;
struct Request{target:PathBuf,start:BusyStart,locked:Box<dyn FnOnce(&Connection)>}
struct State{action:Option<BusyAction>,started:Instant,timeout:Duration,calls:usize}
thread_local!{static REQUEST:RefCell<Option<Request>>=const{RefCell::new(None)};static STATE:RefCell<Option<State>>=const{RefCell::new(None)};}
pub(crate) fn arm(target:PathBuf,start:BusyStart,locked:Box<dyn FnOnce(&Connection)>){REQUEST.with(|slot|assert!(slot.borrow_mut().replace(Request{target,start,locked}).is_none()));}
pub(crate) fn reset(){REQUEST.with(|slot|{slot.borrow_mut().take();});STATE.with(|slot|{slot.borrow_mut().take();});}
fn busy(_prior:i32)->bool{
    let action=STATE.with(|slot|{let mut slot=slot.borrow_mut();let state=slot.as_mut()?;state.calls+=1;state.action.take().map(|action|(action,state.timeout.saturating_sub(state.started.elapsed())))});
    if let Some((action,left))=action{action(left);}
    let retry=STATE.with(|slot|slot.borrow().as_ref().is_some_and(|state|state.started.elapsed()<state.timeout));if retry{std::thread::yield_now();}retry
}
pub(crate) struct Scope<'a>{db:&'a Connection,started:Instant,timeout:Duration,locked:Option<Box<dyn FnOnce(&Connection)>>}
impl Scope<'_>{pub(crate) fn acquired(mut self){assert!(!self.db.is_autocommit());STATE.with(|slot|assert!(slot.borrow().as_ref().is_some_and(|state|state.calls>0),"the final production Connection never encountered SQLITE_BUSY"));if let Some(locked)=self.locked.take(){locked(self.db);}}}
impl Drop for Scope<'_>{fn drop(&mut self){STATE.with(|slot|{slot.borrow_mut().take();});let _=self.db.busy_timeout(self.timeout.saturating_sub(self.started.elapsed()));}}
pub(crate) fn before_begin<'a>(db:&'a Connection,timeout:Duration)->Option<Scope<'a>>{
    let expected=REQUEST.with(|slot|slot.borrow().as_ref().map(|request|request.target.clone()))?;let expected=std::fs::canonicalize(expected).unwrap();
    let paths={let mut statement=db.prepare("PRAGMA database_list").unwrap();let rows=statement.query_map([],|row|row.get::<_,String>(2)).unwrap();rows.collect::<rusqlite::Result<Vec<_>>>().unwrap()};
    if !paths.iter().any(|path|std::fs::canonicalize(path).ok().as_ref()==Some(&expected)){return None;}
    let request=REQUEST.with(|slot|slot.borrow_mut().take()).unwrap();assert!(db.is_autocommit());let action=(request.start)(db);let started=Instant::now();
    STATE.with(|slot|assert!(slot.borrow_mut().replace(State{action:Some(action),started,timeout,calls:0}).is_none()));db.busy_handler(Some(busy)).unwrap();Some(Scope{db,started,timeout,locked:Some(request.locked)})
}
pub(crate) struct Reset;
impl Drop for Reset{fn drop(&mut self){reset();}}
