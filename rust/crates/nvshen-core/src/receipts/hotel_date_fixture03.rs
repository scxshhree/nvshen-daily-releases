use rusqlite::Connection;
use std::{
    cell::RefCell,
    collections::BTreeMap,
    marker::PhantomData,
    path::{Path, PathBuf},
    rc::Rc,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc, Arc, Mutex, OnceLock,
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

const BOUND: Duration = Duration::from_secs(5);
const HOLD: Duration = Duration::from_millis(150);

struct Busy {
    path: PathBuf,
    stage: &'static str,
    observed: AtomicBool,
    callbacks: AtomicUsize,
    installed: AtomicBool,
    locked: AtomicBool,
    committed: AtomicBool,
    started: OnceLock<Instant>,
    signal: mpsc::Sender<()>,
}
#[derive(Default)]
struct Inner {
    entered: bool,
    worker: Option<JoinHandle<Result<(), String>>>,
    busy: Option<Arc<Busy>>,
}
struct Arm {
    path: PathBuf,
    source: PathBuf,
    stage: &'static str,
    inner: Mutex<Inner>,
}
type Registry = Mutex<BTreeMap<PathBuf, Arc<Arm>>>;
static REGISTRY: OnceLock<Registry> = OnceLock::new();
std::thread_local! {
    static ACTIVE: RefCell<Option<Arc<Busy>>> = const { RefCell::new(None) };
}
fn registry() -> &'static Registry {
    REGISTRY.get_or_init(|| Mutex::new(BTreeMap::new()))
}
fn failure(message: &str) -> String {
    format!("Hotel Date SQL fixture03: {message}")
}

pub(crate) struct Registration {
    arm: Arc<Arm>,
    finished: bool,
}
pub(crate) struct Observation {
    pub(crate) stage: &'static str,
    pub(crate) busy_callbacks: usize,
    pub(crate) held_and_contended: bool,
    pub(crate) worker_joined: bool,
}
pub(crate) fn arm(path: &Path, source: &Path, stage: &'static str) -> Result<Registration, String> {
    if !path.is_absolute()
        || !source.is_absolute()
        || path == source
        || !matches!(stage, "run-reserve" | "step-reserve" | "step-prepare")
    {
        return Err(failure("invalid journal/source/stage"));
    }
    let arm = Arc::new(Arm {
        path: path.into(),
        source: source.into(),
        stage,
        inner: Mutex::new(Inner::default()),
    });
    let mut registry = registry()
        .lock()
        .map_err(|_| failure("registry poisoned"))?;
    if registry.contains_key(path) {
        return Err(failure("journal is already armed"));
    }
    registry.insert(path.into(), arm.clone());
    Ok(Registration {
        arm,
        finished: false,
    })
}

fn worker(
    arm: &Arm,
    busy: &Busy,
    ready: &mpsc::Sender<Result<(), String>>,
    contended: mpsc::Receiver<()>,
) -> Result<(), String> {
    let db = Connection::open(&arm.path).map_err(|error| failure(&error.to_string()))?;
    db.busy_timeout(BOUND)
        .map_err(|error| failure(&error.to_string()))?;
    db.execute_batch("BEGIN IMMEDIATE")
        .map_err(|error| failure(&error.to_string()))?;
    busy.locked.store(true, Ordering::SeqCst);
    eprintln!("DATE38_SQL_FIXTURE stage={} event=lock_ready", arm.stage);
    ready
        .send(Ok(()))
        .map_err(|_| failure("entry receiver disappeared"))?;
    contended
        .recv_timeout(BOUND)
        .map_err(|_| failure("named journal connection never contended"))?;
    if !busy.observed.load(Ordering::SeqCst) {
        return Err(failure("busy signal lacked SQLite observation"));
    }
    std::thread::sleep(HOLD);
    let mut bytes = std::fs::read(&arm.source).map_err(|error| failure(&error.to_string()))?;
    bytes.push(b' ');
    std::fs::write(&arm.source, bytes).map_err(|error| failure(&error.to_string()))?;
    eprintln!(
        "DATE38_SQL_FIXTURE stage={} event=source_changed",
        arm.stage
    );
    std::thread::sleep(HOLD);
    db.execute_batch("COMMIT")
        .map_err(|error| failure(&error.to_string()))?;
    busy.committed.store(true, Ordering::SeqCst);
    eprintln!("DATE38_SQL_FIXTURE stage={} event=committed", arm.stage);
    Ok(())
}

// This guard lives only across one synchronous, originally timed receipt call.
pub(crate) struct Entry {
    busy: Arc<Busy>,
    _same_thread: PhantomData<Rc<()>>,
}
pub(crate) fn enter(path: &Path, stage: &'static str) -> Result<Option<Entry>, String> {
    let selected = registry()
        .lock()
        .map_err(|_| failure("registry poisoned"))?
        .get(path)
        .cloned();
    let Some(arm) = selected.filter(|arm| arm.stage == stage) else {
        return Ok(None);
    };
    let mut inner = arm
        .inner
        .lock()
        .map_err(|_| failure("entry state poisoned"))?;
    if inner.entered {
        return Ok(None);
    }
    if ACTIVE.with(|slot| slot.borrow().is_some()) {
        return Err(failure("nested receipt entry"));
    }
    inner.entered = true;
    let (signal, contended) = mpsc::channel();
    let busy = Arc::new(Busy {
        path: path.into(),
        stage,
        observed: AtomicBool::new(false),
        callbacks: AtomicUsize::new(0),
        installed: AtomicBool::new(false),
        locked: AtomicBool::new(false),
        committed: AtomicBool::new(false),
        started: OnceLock::new(),
        signal,
    });
    let (ready, locked) = mpsc::channel();
    let owner = arm.clone();
    let state = busy.clone();
    inner.busy = Some(busy.clone());
    inner.worker = Some(std::thread::spawn(move || {
        let result = worker(&owner, &state, &ready, contended);
        if let Err(error) = &result {
            let _ = ready.send(Err(error.clone()));
        }
        result
    }));
    drop(inner);
    locked
        .recv_timeout(BOUND)
        .map_err(|_| failure("lock-ready deadline expired"))??;
    if !busy.locked.load(Ordering::SeqCst) {
        return Err(failure("lock-ready without an acquired transaction"));
    }
    ACTIVE.with(|slot| *slot.borrow_mut() = Some(busy.clone()));
    Ok(Some(Entry {
        busy,
        _same_thread: PhantomData,
    }))
}
impl Drop for Entry {
    fn drop(&mut self) {
        ACTIVE.with(|slot| {
            let mut current = slot.borrow_mut();
            if current
                .as_ref()
                .is_some_and(|value| Arc::ptr_eq(value, &self.busy))
            {
                *current = None;
            }
        });
    }
}
fn sqlite_busy(_: i32) -> bool {
    ACTIVE.with(|slot| {
        let Some(busy) = slot.borrow().clone() else {
            return false;
        };
        let started = busy.started.get_or_init(Instant::now);
        busy.callbacks.fetch_add(1, Ordering::SeqCst);
        if !busy.observed.swap(true, Ordering::SeqCst) {
            eprintln!("DATE38_SQL_FIXTURE stage={} event=sqlite_busy", busy.stage);
            if busy.signal.send(()).is_err() {
                return false;
            }
        }
        if started.elapsed() >= BOUND {
            return false;
        }
        // SQLite retries the actual locked statement; no artificial callback sleep.
        std::thread::yield_now();
        true
    })
}
pub(crate) fn connection(path: &Path, db: &Connection) -> Result<(), String> {
    ACTIVE.with(|slot| {
        let selected = slot.borrow().clone().filter(|busy| busy.path == path);
        let Some(busy) = selected else {
            return Ok(());
        };
        if busy.installed.swap(true, Ordering::SeqCst) {
            return Err(failure("entry attempted more than one journal connection"));
        }
        db.busy_handler(Some(sqlite_busy))
            .map_err(|error| failure(&error.to_string()))
    })
}

impl Registration {
    fn finish_inner(&mut self) -> Result<Observation, String> {
        let mut entries = registry()
            .lock()
            .map_err(|_| failure("registry poisoned"))?;
        if !entries
            .get(&self.arm.path)
            .is_some_and(|value| Arc::ptr_eq(value, &self.arm))
        {
            return Err(failure("per-journal registration changed"));
        }
        entries.remove(&self.arm.path);
        drop(entries);
        let (entered, worker, busy) = {
            let mut inner = self
                .arm
                .inner
                .lock()
                .map_err(|_| failure("entry state poisoned"))?;
            (inner.entered, inner.worker.take(), inner.busy.clone())
        };
        if let Some(worker) = worker {
            worker.join().map_err(|_| failure("worker panicked"))??;
        } else {
            return Err(failure("named receipt entry never arrived"));
        }
        let busy = busy.ok_or_else(|| failure("entry state missing"))?;
        let callbacks = busy.callbacks.load(Ordering::SeqCst);
        let actual = entered
            && busy.locked.load(Ordering::SeqCst)
            && busy.installed.load(Ordering::SeqCst)
            && busy.observed.load(Ordering::SeqCst)
            && callbacks > 0
            && busy.committed.load(Ordering::SeqCst);
        if !actual {
            return Err(failure(
                "held transaction lacked real receipt contention or commit",
            ));
        }
        Ok(Observation {
            stage: self.arm.stage,
            busy_callbacks: callbacks,
            held_and_contended: true,
            worker_joined: true,
        })
    }
    pub(crate) fn finish(mut self) -> Result<Observation, String> {
        let result = self.finish_inner();
        self.finished = true;
        result
    }
}
impl Drop for Registration {
    fn drop(&mut self) {
        if self.finished {
            return;
        }
        if let Err(error) = self.finish_inner() {
            eprintln!("{error}");
        }
    }
}

#[cfg(test)]
#[path = "hotel_date_fixture03_tests.rs"]
mod tests;
