//! Opt-in local phase diagnostics; no production guard or clock mutation.
use super::*;
use std::{cell::RefCell, time::Instant};

type Hook = Box<dyn FnMut(&'static str)>;

struct InstalledState {
    hook: Hook,
    started: Instant,
    previous: Instant,
    ordinal: usize,
}

thread_local! {
    static INSTALLED: RefCell<Option<InstalledState>> = const { RefCell::new(None) };
}

pub(super) struct Registration;

pub(super) fn install(hook: impl FnMut(&'static str) + 'static) -> Registration {
    INSTALLED.with(|slot| {
        let mut slot = slot.borrow_mut();
        assert!(
            slot.is_none(),
            "Tower boundary diagnostic hook already installed"
        );
        let at = Instant::now();
        *slot = Some(InstalledState {
            hook: Box::new(hook),
            started: at,
            previous: at,
            ordinal: 0,
        });
    });
    Registration
}

pub(super) fn checkpoint(label: &'static str, clock: &NativeTime, session: &Session) {
    INSTALLED.with(|slot| {
        let mut slot = slot.borrow_mut();
        let Some(state) = slot.as_mut() else {
            return;
        };
        let at = Instant::now();
        state.ordinal += 1;
        eprintln!(
            "[tower-boundary03-phase] index={} label={label} elapsed_ms={} gap_ms={} \
             native_clock_sequence={} native_role_sequence={} connected={} \
             cached_observation={:?} cached_mutation={:?} expired_only={:?}",
            state.ordinal,
            at.duration_since(state.started).as_millis(),
            at.duration_since(state.previous).as_millis(),
            session.native_clock_sequence(),
            session.native_role_sequence(),
            session.is_connected(),
            clock.server_time_for(session, NativeClockUse::Observation),
            clock.server_time_for(session, NativeClockUse::MutationPreparation),
            clock.expired_observation_time(session),
        );
        state.previous = at;
        (state.hook)(label);
        let held = at.elapsed();
        if held.as_millis() >= 1 {
            eprintln!(
                "[tower-boundary03-phase-return] label={label} hook_ms={} \
                 native_clock_sequence={} cached_observation={:?} expired_only={:?}",
                held.as_millis(),
                session.native_clock_sequence(),
                clock.server_time_for(session, NativeClockUse::Observation),
                clock.expired_observation_time(session),
            );
        }
    });
}

impl Drop for Registration {
    fn drop(&mut self) {
        INSTALLED.with(|slot| {
            slot.borrow_mut().take();
        });
    }
}
