//! Test-only contention on the real typed Idle confirmation Connection.
//! The worker mutates only after SQLite reports BEGIN IMMEDIATE busy.
use rusqlite::{params, Connection};
use std::{
    cell::RefCell,
    collections::BTreeMap,
    marker::PhantomData,
    path::{Path, PathBuf},
    rc::Rc,
    sync::{atomic::{AtomicBool, AtomicUsize, Ordering}, mpsc, Arc, Mutex, OnceLock},
    thread::JoinHandle,
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Change { Control, Cycle, BeforeRaw }
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Row {
    pub(crate) id: String, pub(crate) identity: String, pub(crate) action: String,
    pub(crate) task: String, pub(crate) cycle: String, pub(crate) day: i64,
    pub(crate) before: String, pub(crate) state: String, pub(crate) after: Option<String>,
}
pub(crate) fn row(db: &Connection, id: Option<&str>) -> Result<Row, String> {
    let sql = "SELECT id,identity,action,task,cycle,day,before_json,state,after_json
               FROM free_reward_receipts WHERE task='hangji' AND (?1 IS NULL OR id=?1)";
    let mut query = db.prepare(sql).map_err(|e| e.to_string())?;
    let rows = query.query_map([id], |r| Ok(Row { id:r.get(0)?, identity:r.get(1)?,
        action:r.get(2)?, task:r.get(3)?, cycle:r.get(4)?, day:r.get(5)?,
        before:r.get(6)?, state:r.get(7)?, after:r.get(8)? }))
        .map_err(|e|e.to_string())?.collect::<rusqlite::Result<Vec<_>>>().map_err(|e|e.to_string())?;
    if rows.len()!=1 { return Err("Idle confirm fixture needs exactly one original row".into()); }
    Ok(rows.into_iter().next().unwrap())
}
struct ChangedRows { original: Row, committed: Row }
struct Arm {
    path: PathBuf, change: Change,
    entered: AtomicBool, installed: AtomicBool, callbacks: AtomicUsize,
    contended: AtomicBool, committed: AtomicBool, locked: AtomicBool,
    started: OnceLock<Instant>, signal: Mutex<Option<mpsc::Sender<()>>>,
    worker: Mutex<Option<JoinHandle<Result<ChangedRows, String>>>>,
}
type Registry = Mutex<BTreeMap<PathBuf, Arc<Arm>>>;
static REGISTRY: OnceLock<Registry> = OnceLock::new();
thread_local! { static ACTIVE: RefCell<Option<Arc<Arm>>> = const { RefCell::new(None) }; }
fn registry() -> &'static Registry { REGISTRY.get_or_init(||Mutex::new(BTreeMap::new())) }
pub(crate) struct Registration { arm: Arc<Arm>, finished: bool }
pub(crate) struct Observation {
    pub(crate) original: Row, pub(crate) committed: Row,
    pub(crate) busy_callbacks: usize, pub(crate) locked_after_worker_commit: bool,
}
pub(crate) fn arm(path: &Path, change: Change) -> Result<Registration, String> {
    if !path.is_absolute() { return Err("Idle confirm fixture path is not absolute".into()); }
    let arm=Arc::new(Arm { path:path.into(), change, entered:AtomicBool::new(false),
        installed:AtomicBool::new(false), callbacks:AtomicUsize::new(0),
        contended:AtomicBool::new(false), committed:AtomicBool::new(false), locked:AtomicBool::new(false),
        started:OnceLock::new(), signal:Mutex::new(None), worker:Mutex::new(None) });
    let mut registrations=registry().lock().map_err(|_|"Idle confirm fixture registry poisoned")?;
    if registrations.contains_key(path) { return Err("Idle confirm fixture path already armed".into()); }
    registrations.insert(path.into(),arm.clone());
    Ok(Registration { arm, finished:false })
}
pub(crate) struct Entry { arm: Arc<Arm>, _same_thread: PhantomData<Rc<()>> }
pub(crate) fn enter(path: &Path) -> Result<Option<Entry>, String> {
    let arm=registry().lock().map_err(|_|"Idle confirm fixture registry poisoned")?.get(path).cloned();
    let Some(arm)=arm else { return Ok(None); };
    if arm.entered.swap(true,Ordering::SeqCst) || ACTIVE.with(|s|s.borrow().is_some()) {
        return Err("Idle confirm fixture entered twice or nested".into());
    }
    ACTIVE.with(|s|*s.borrow_mut()=Some(arm.clone()));
    Ok(Some(Entry { arm, _same_thread:PhantomData }))
}
impl Drop for Entry {
    fn drop(&mut self) { ACTIVE.with(|s| {
        if s.borrow().as_ref().is_some_and(|arm|Arc::ptr_eq(arm,&self.arm)) {
            *s.borrow_mut()=None;
        }
    }); }
}
fn sqlite_busy(_: i32) -> bool {
    ACTIVE.with(|s| {
        let Some(arm)=s.borrow().clone() else { return false; };
        arm.callbacks.fetch_add(1,Ordering::SeqCst);
        if !arm.contended.swap(true,Ordering::SeqCst) {
            let signal=arm.signal.lock().ok().and_then(|s|s.clone());
            if signal.is_none_or(|s|s.send(()).is_err()) { return false; }
        }
        if arm.started.get_or_init(Instant::now).elapsed()>=Duration::from_secs(5) { return false; }
        std::thread::yield_now(); true
    })
}
fn worker(arm: &Arm, ready: mpsc::Sender<Result<(),String>>, busy: mpsc::Receiver<()>) -> Result<ChangedRows,String> {
    let db=Connection::open(&arm.path).map_err(|e|e.to_string())?;
    db.busy_timeout(Duration::from_secs(5)).map_err(|e|e.to_string())?;
    db.execute_batch("BEGIN IMMEDIATE").map_err(|e|e.to_string())?;
    let original=row(&db,None)?;
    if original.state!="attempted" || original.after.is_some() || original.action!="\"IdleReward\"" {
        return Err("Idle confirm worker did not find the actual attempted 13018".into());
    }
    ready.send(Ok(())).map_err(|_|"Idle confirm ready receiver disappeared")?;
    busy.recv_timeout(Duration::from_secs(5)).map_err(|_|"Real BEGIN IMMEDIATE did not contend")?;
    if !arm.contended.load(Ordering::SeqCst) { return Err("Idle confirm missing busy observation".into()); }
    let changed=match arm.change {
        Change::Control=>0,
        Change::Cycle=>db.execute("UPDATE free_reward_receipts SET cycle=? WHERE id=? AND state='attempted'",
            params![format!("{}-legal-changed",original.cycle),original.id]).map_err(|e|e.to_string())?,
        Change::BeforeRaw=>db.execute("UPDATE free_reward_receipts SET before_json=? WHERE id=? AND state='attempted'",
            params![format!("{} ",original.before),original.id]).map_err(|e|e.to_string())?,
    };
    if changed!=usize::from(arm.change!=Change::Control) { return Err("Idle confirm worker changed unexpected rows".into()); }
    let committed=row(&db,Some(&original.id))?;
    db.execute_batch("COMMIT").map_err(|e|e.to_string())?;
    arm.committed.store(true,Ordering::SeqCst);
    Ok(ChangedRows { original, committed })
}
pub(crate) fn before_immediate(path: &Path, db: &Connection) -> Result<(),String> {
    let arm=ACTIVE.with(|s|s.borrow().clone().filter(|arm|arm.path==path));
    let Some(arm)=arm else { return Ok(()); };
    if !db.is_autocommit() || arm.installed.swap(true,Ordering::SeqCst) {
        return Err("Idle confirm fixture did not attach to one pre-BEGIN Connection".into());
    }
    let (signal,busy)=mpsc::channel();
    *arm.signal.lock().map_err(|_|"Idle confirm signal poisoned")?=Some(signal);
    db.busy_handler(Some(sqlite_busy)).map_err(|e|e.to_string())?;
    let (ready,waiting)=mpsc::channel();
    let selected=arm.clone();
    *arm.worker.lock().map_err(|_|"Idle confirm worker poisoned")?=Some(std::thread::spawn(move || {
        let result=worker(&selected,ready.clone(),busy);
        if let Err(cause)=&result { let _=ready.send(Err(cause.clone())); }
        result
    }));
    waiting.recv_timeout(Duration::from_secs(5)).map_err(|_|"Idle confirm worker did not lock")??;
    Ok(())
}
pub(crate) fn locked(path: &Path, db: &Connection) -> Result<(),String> {
    let arm=ACTIVE.with(|s|s.borrow().clone().filter(|arm|arm.path==path));
    let Some(arm)=arm else { return Ok(()); };
    // COMMIT releases SQLite's lock just before the worker records completion.
    // Wait for that observation without changing or retrying the transaction.
    let started=Instant::now();
    while !arm.committed.load(Ordering::SeqCst) && started.elapsed()<Duration::from_secs(5) {
        std::thread::yield_now();
    }
    if db.is_autocommit() || !arm.installed.load(Ordering::SeqCst)
        || !arm.contended.load(Ordering::SeqCst) || !arm.committed.load(Ordering::SeqCst)
    { return Err("Idle confirm callback did not run after real lock wait and worker COMMIT".into()); }
    arm.locked.store(true,Ordering::SeqCst); Ok(())
}
impl Registration {
    pub(crate) fn finish(mut self) -> Result<Observation,String> {
        registry().lock().map_err(|_|"Idle confirm registry poisoned")?.remove(&self.arm.path);
        self.finished=true;
        let worker=self.arm.worker.lock().map_err(|_|"Idle confirm worker poisoned")?.take()
            .ok_or("Typed Idle confirmation did not enter the real SQL boundary")?;
        let rows=worker.join().map_err(|_|"Idle confirm worker panicked")??;
        let busy_callbacks=self.arm.callbacks.load(Ordering::SeqCst);
        if busy_callbacks==0 || !self.arm.locked.load(Ordering::SeqCst) {
            return Err("Idle confirm did not observe actual BEGIN contention and locked callback".into());
        }
        Ok(Observation { original:rows.original, committed:rows.committed, busy_callbacks,
            locked_after_worker_commit:self.arm.locked.load(Ordering::SeqCst) })
    }
}
impl Drop for Registration {
    fn drop(&mut self) {
        if !self.finished {
            if let Ok(mut registrations)=registry().lock() { registrations.remove(&self.arm.path); }
            if let Ok(mut worker)=self.arm.worker.lock() { if let Some(worker)=worker.take() { let _=worker.join(); } }
        }
    }
}
