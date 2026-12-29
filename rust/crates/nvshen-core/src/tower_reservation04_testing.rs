//! Per-original-session test hooks; callbacks never hold the registry lock.
use super::*;
use std::sync::{Arc, Mutex, OnceLock};

type Hook = dyn Fn(&'static str, &CancellationToken) + Send + Sync;
type Entry = (crate::assets::SessionNonce, Arc<Hook>);
static INSTALLED: OnceLock<Mutex<Vec<Entry>>> = OnceLock::new();

pub(crate) struct Registration {
    nonce: crate::assets::SessionNonce,
    hook: Arc<Hook>,
}

pub(crate) fn install(
    nonce: crate::assets::SessionNonce,
    hook: impl Fn(&'static str, &CancellationToken) + Send + Sync + 'static,
) -> Registration {
    let hook: Arc<Hook> = Arc::new(hook);
    let mut installed = INSTALLED.get_or_init(Mutex::default).lock().unwrap();
    assert!(
        !installed.iter().any(|entry| entry.0 == nonce),
        "Tower04 hook already installed for this original session",
    );
    installed.push((nonce, Arc::clone(&hook)));
    Registration { nonce, hook }
}

pub(super) fn checkpoint(
    nonce: crate::assets::SessionNonce,
    phase: &'static str,
    stop: &CancellationToken,
) {
    let hook = INSTALLED.get_or_init(Mutex::default).lock().unwrap()
        .iter()
        .find(|entry| entry.0 == nonce)
        .map(|entry| Arc::clone(&entry.1));
    if let Some(hook) = hook {
        hook(phase, stop);
    }
}

impl Drop for Registration {
    fn drop(&mut self) {
        let mut installed = INSTALLED.get_or_init(Mutex::default).lock().unwrap();
        let index = installed.iter().position(|entry| {
            entry.0 == self.nonce && Arc::ptr_eq(&entry.1, &self.hook)
        }).expect("Tower04 registration must retain its exact session and callback");
        installed.remove(index);
    }
}
