//! Diagnostic-only SQLite busy observation; never attached to production builds.
use rusqlite::Connection;
use std::{
    cell::RefCell,
    sync::mpsc::Sender,
    thread,
    time::{Duration, Instant},
};

struct Active {
    first_busy: Option<Sender<()>>,
    started: Instant,
}

thread_local! {
    static NEXT: RefCell<Option<Sender<()>>> = const { RefCell::new(None) };
    static ACTIVE: RefCell<Option<Active>> = const { RefCell::new(None) };
}

pub(crate) fn observe_next_existing_open(first_busy: Sender<()>) -> Result<(), String> {
    NEXT.with(|slot| {
        let mut slot = slot.borrow_mut();
        if slot.is_some() {
            return Err("A diagnostic SQLite wait observer is already armed".into());
        }
        *slot = Some(first_busy);
        Ok(())
    })
}

fn busy(_attempt: i32) -> bool {
    ACTIVE.with(|slot| {
        let mut slot = slot.borrow_mut();
        let Some(active) = slot.as_mut() else { return false };
        if let Some(notify) = active.first_busy.take() {
            if notify.send(()).is_err() { return false; }
        }
        if active.started.elapsed() >= Duration::from_secs(5) { return false; }
        thread::yield_now();
        active.started.elapsed() < Duration::from_secs(5)
    })
}

/// Add only to the ORIGINAL ReceiptOrigin::database, immediately before BEGIN.
/// With no explicitly armed diagnostic observer, the original busy_timeout is untouched.
pub(crate) fn install_pending(db: &Connection) -> Result<(), String> {
    let pending = NEXT.with(|slot| slot.borrow_mut().take());
    if let Some(first_busy) = pending {
        ACTIVE.with(|slot| {
            *slot.borrow_mut() = Some(Active {
                first_busy: Some(first_busy),
                started: Instant::now(),
            });
        });
        if db.busy_handler(Some(busy)).is_err() {
            ACTIVE.with(|slot| *slot.borrow_mut() = None);
            return Err("The diagnostic SQLite wait observer could not be installed".into());
        }
    }
    Ok(())
}
