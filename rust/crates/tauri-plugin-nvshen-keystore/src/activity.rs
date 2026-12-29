//! Activity callbacks publish physical foreground state before queued UI events.
use jni::{objects::JObject, sys::{jboolean, JNI_TRUE}, JNIEnv};
use std::sync::atomic::{AtomicBool, Ordering};

static RESUMED: AtomicBool = AtomicBool::new(false);

pub fn is_resumed() -> bool { RESUMED.load(Ordering::SeqCst) }

pub(super) fn retain_native_entry() {
    std::hint::black_box(Java_com_nvshen_keystore_KeystorePlugin_setActivityResumed as *const ());
}

#[no_mangle]
pub extern "system" fn Java_com_nvshen_keystore_KeystorePlugin_setActivityResumed(
    _env: JNIEnv<'_>, _this: JObject<'_>, resumed: jboolean,
) {
    RESUMED.store(resumed == JNI_TRUE, Ordering::SeqCst);
}
