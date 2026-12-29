//! Test-only boundaries; every operation itself remains in the real owner.
type Hook=(&'static str,Box<dyn FnOnce()>);
thread_local!{static HOOK:std::cell::RefCell<Option<Hook>>=const{std::cell::RefCell::new(None)};}
pub(crate) fn arm(phase:&'static str,hook:Box<dyn FnOnce()>){HOOK.with(|slot|assert!(slot.borrow_mut().replace((phase,hook)).is_none()));}
pub(crate) fn point(phase:&'static str){let hook=HOOK.with(|slot|{let mut held=slot.borrow_mut();if held.as_ref().is_some_and(|(target,_)|*target==phase){held.take().map(|(_,hook)|hook)}else{None}});if let Some(hook)=hook{hook();}}
pub(super) fn after_state_commit(progress:&super::Progress){if progress.terminal.is_none()&&progress.steps.last().is_some_and(|step|step.after.is_some()){point("state");}}

pub(crate) fn clear_composite_origin_test_hook(){HOOK.with(|slot|*slot.borrow_mut()=None);}

// Armed observation of the exact original Pass Connection at BEGIN IMMEDIATE.
// No production connection, row, permit or completion is manufactured here.
type OriginSqlHook = Box<dyn FnOnce(&rusqlite::Connection)>;
struct OriginSqlArm {before:OriginSqlHook,busy:Box<dyn FnOnce()>,locked:OriginSqlHook}
struct OriginBusyState {began:std::time::Instant,first:Option<Box<dyn FnOnce()>>}
thread_local! {
    static ORIGIN_SQL_ARM:std::cell::RefCell<Option<OriginSqlArm>>=const{std::cell::RefCell::new(None)};
    static ORIGIN_SQL_BUSY:std::cell::RefCell<Option<OriginBusyState>>=const{std::cell::RefCell::new(None)};
}
pub(crate) fn arm_composite_origin_sql_wait(before:OriginSqlHook,busy:Box<dyn FnOnce()>,locked:OriginSqlHook) {
    ORIGIN_SQL_ARM.with(|slot|assert!(slot.borrow_mut().replace(OriginSqlArm{before,busy,locked}).is_none()));
}
fn composite_origin_actual_busy(_count:i32)->bool {
    // SQLite invokes this callback only after the very Connection supplied by
    // socket_guard_v8 encounters SQLITE_BUSY. Release its RefCell before the
    // test signals the independently held lock's owner.
    let callback=ORIGIN_SQL_BUSY.with(|slot|slot.borrow_mut().as_mut().and_then(|state|state.first.take()));
    if let Some(callback)=callback {callback();}
    ORIGIN_SQL_BUSY.with(|slot|slot.borrow().as_ref().is_some_and(|state|state.began.elapsed()<std::time::Duration::from_secs(5)))
}
pub(crate) struct CompositeOriginBusyScope<'a> {db:&'a rusqlite::Connection,locked:Option<OriginSqlHook>}
impl CompositeOriginBusyScope<'_> {
    pub(crate) fn locked(&mut self) {
        assert!(!self.db.is_autocommit(),"original BEGIN IMMEDIATE must really succeed");
        if let Some(hook)=self.locked.take(){hook(self.db);}
    }
}
impl Drop for CompositeOriginBusyScope<'_> {
    fn drop(&mut self) {
        // Return this same connection to its original five-second busy policy
        // before any original canonical/foreign check or socket publication.
        let _=self.db.busy_timeout(std::time::Duration::from_secs(5));
        ORIGIN_SQL_BUSY.with(|slot|{slot.borrow_mut().take();});
    }
}
pub(crate) fn composite_origin_before_begin(db:&rusqlite::Connection)->rusqlite::Result<Option<CompositeOriginBusyScope<'_>>> {
    let armed=ORIGIN_SQL_ARM.with(|slot|slot.borrow_mut().take());
    let Some(OriginSqlArm{before,busy,locked})=armed else{return Ok(None);};
    assert!(db.is_autocommit());
    ORIGIN_SQL_BUSY.with(|slot|assert!(slot.borrow_mut().replace(OriginBusyState{began:std::time::Instant::now(),first:Some(busy)}).is_none()));
    let scope=CompositeOriginBusyScope{db,locked:Some(locked)};
    db.busy_handler(Some(composite_origin_actual_busy))?;
    before(db);
    Ok(Some(scope))
}
pub(crate) fn clear_composite_origin_sql_wait() {
    ORIGIN_SQL_ARM.with(|slot|{slot.borrow_mut().take();});
    ORIGIN_SQL_BUSY.with(|slot|{slot.borrow_mut().take();});
}
