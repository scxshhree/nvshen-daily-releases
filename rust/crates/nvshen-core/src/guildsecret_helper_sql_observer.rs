//! Only tests observe the actual held native SQL connection and original Result.
use rusqlite::{Connection,types::Value};
pub(crate) struct Observation{pub(crate) kind:&'static str,pub(crate) canonical:Vec<Value>,pub(crate) rejection:Option<String>}
type Hook=(&'static str,Box<dyn FnOnce(Observation)>);
thread_local!{static HOOK:std::cell::RefCell<Option<Hook>>=const{std::cell::RefCell::new(None)};}
pub(crate) fn set(kind:&'static str,hook:Box<dyn FnOnce(Observation)>){HOOK.with(|held|assert!(held.borrow_mut().replace((kind,hook)).is_none()));}
pub(crate) fn observe(kind:&'static str,db:&Connection,table:&str,id:&str,result:&Result<(),super::Error>){
    let hook=HOOK.with(|held|{let mut held=held.borrow_mut();if held.as_ref().is_some_and(|(expected,_)|*expected==kind){held.take()}else{None}});let Some((_,hook))=hook else{return;};
    assert!(!db.is_autocommit());assert!(matches!(table,"helper_attempts_v1"|"guildsecret_attempts_v1"));
    let canonical=db.query_row(&format!("SELECT rowid,id,identity,role_key,record_json FROM {table} WHERE id=?"),[id],|row|(0..5).map(|column|row.get(column)).collect::<rusqlite::Result<Vec<Value>>>()).unwrap();
    hook(Observation{kind,canonical,rejection:result.as_ref().err().map(ToString::to_string)});
}
pub(crate) struct Reset;
impl Drop for Reset{fn drop(&mut self){HOOK.with(|held|{held.borrow_mut().take();});reset_busy();}}

// Test-only handoff at the actual final Connection, after ATTACH and before BEGIN.
// The holder changes only real donor history; release is triggered by SQLite busy.
type BusyAction=Box<dyn FnOnce(std::time::Duration)>;
type BusyStart=Box<dyn FnOnce(&Connection)->BusyAction>;
struct BusyRequest{target:std::path::PathBuf,start:BusyStart,locked:Box<dyn FnOnce(&Connection)>}
struct BusyState{action:Option<BusyAction>,started:std::time::Instant,timeout:std::time::Duration,calls:usize}
thread_local!{
    static BUSY_REQUEST:std::cell::RefCell<Option<BusyRequest>>=const{std::cell::RefCell::new(None)};
    static BUSY_STATE:std::cell::RefCell<Option<BusyState>>=const{std::cell::RefCell::new(None)};
}
pub(crate) fn arm_busy(target:std::path::PathBuf,start:BusyStart,locked:Box<dyn FnOnce(&Connection)>){
    BUSY_REQUEST.with(|slot|assert!(slot.borrow_mut().replace(BusyRequest{target,start,locked}).is_none()));
}
pub(crate) fn reset_busy(){BUSY_REQUEST.with(|slot|{slot.borrow_mut().take();});BUSY_STATE.with(|slot|{slot.borrow_mut().take();});}
fn real_busy(_previous:i32)->bool{
    let action=BUSY_STATE.with(|slot|{let mut slot=slot.borrow_mut();let state=slot.as_mut()?;state.calls+=1;
        state.action.take().map(|action|(action,state.timeout.saturating_sub(state.started.elapsed())))
    });
    // Never hold the RefCell borrow while the holder commits and signals back.
    if let Some((action,remaining))=action{action(remaining);}
    let retry=BUSY_STATE.with(|slot|slot.borrow().as_ref().is_some_and(|state|state.started.elapsed()<state.timeout));
    if retry{std::thread::yield_now();}retry
}
pub(crate) struct BusyScope<'a>{db:&'a Connection,timeout:std::time::Duration,locked:Option<Box<dyn FnOnce(&Connection)>>}
impl BusyScope<'_>{
    pub(crate) fn acquired(mut self){
        assert!(!self.db.is_autocommit(),"actual final BEGIN did not acquire its transaction");
        BUSY_STATE.with(|slot|assert!(slot.borrow().as_ref().is_some_and(|state|state.calls>0),"SQLite never reported busy on this final Connection"));
        if let Some(locked)=self.locked.take(){locked(self.db);}
    }
}
impl Drop for BusyScope<'_>{fn drop(&mut self){BUSY_STATE.with(|slot|{slot.borrow_mut().take();});let _=self.db.busy_timeout(self.timeout);}}
pub(crate) fn before_begin<'a>(db:&'a Connection,timeout:std::time::Duration)->Option<BusyScope<'a>>{
    let target=BUSY_REQUEST.with(|slot|slot.borrow().as_ref().map(|request|request.target.clone()))?;
    let target=std::fs::canonicalize(target).expect("real target must already exist before observing BEGIN");
    let names={let mut statement=db.prepare("PRAGMA database_list").unwrap();let rows=statement.query_map([],|row|row.get::<_,String>(2)).unwrap();rows.collect::<rusqlite::Result<Vec<_>>>().unwrap()};
    if !names.iter().any(|name|std::fs::canonicalize(name).ok().as_ref()==Some(&target)){return None;}
    let request=BUSY_REQUEST.with(|slot|slot.borrow_mut().take()).unwrap();
    assert!(db.is_autocommit(),"observe the final writer's first BEGIN, not a replacement transaction");
    let action=(request.start)(db);
    BUSY_STATE.with(|slot|assert!(slot.borrow_mut().replace(BusyState{action:Some(action),started:std::time::Instant::now(),timeout,calls:0}).is_none()));
    db.busy_handler(Some(real_busy)).unwrap();
    Some(BusyScope{db,timeout,locked:Some(request.locked)})
}
