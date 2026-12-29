use jni::{
    objects::{GlobalRef, JObject, JString, JValue},
    sys::{jboolean, JNI_FALSE, JNI_TRUE},
    JNIEnv, JavaVM,
};
use std::{
    fs::File,
    os::fd::{BorrowedFd, FromRawFd},
    sync::OnceLock,
};

use super::{WriteFailure, READ_FAILED, UNAVAILABLE, WRITE_FAILED, WRITE_UNCONFIRMED};

const OPEN_NEW_SIGNATURE: &str = "(Ljava/lang/String;)Landroid/os/ParcelFileDescriptor;";

struct Documents {
    vm: JavaVM,
    helper: GlobalRef,
}
static DOCUMENTS: OnceLock<Documents> = OnceLock::new();
pub(super) fn initialized() -> bool {
    DOCUMENTS.get().is_some()
}
pub(super) fn retain_native_entry() {
    std::hint::black_box(Java_com_nvshen_keystore_KeystorePlugin_installDocuments as *const ());
}

fn open(uri: &str, method: &str) -> Result<File, String> {
    let documents = DOCUMENTS.get().ok_or(UNAVAILABLE)?;
    let mut env = documents
        .vm
        .attach_current_thread()
        .map_err(|_| UNAVAILABLE)?;
    let opened = env.with_local_frame(4, |env| -> jni::errors::Result<i32> {
        let uri = env.new_string(uri)?;
        let fd = env
            .call_method(
                documents.helper.as_obj(),
                method,
                "(Ljava/lang/String;)I",
                &[JValue::Object(uri.as_ref())],
            )?
            .i()?;
        if fd < 0 {
            return Err(jni::errors::Error::NullPtr("Migration document descriptor"));
        }
        Ok(fd)
    });
    if opened.is_err() {
        let _ = env.exception_clear();
    }
    let fd = opened.map_err(|_| "Android migration document open failed")?;
    // Java detached this selected descriptor; File becomes its sole owner.
    Ok(unsafe { File::from_raw_fd(fd) })
}

pub(super) fn open_read(uri: &str, maximum: usize) -> Result<File, String> {
    let file = open(uri, "openReadContent")?;
    let metadata = file.metadata().map_err(|_| READ_FAILED)?;
    if metadata.is_file() && metadata.len() > maximum as u64 {
        return Err(READ_FAILED.into());
    }
    Ok(file)
}

pub(super) fn read(uri: &str, maximum: usize) -> Result<Vec<u8>, String> {
    super::read_bounded(open_read(uri, maximum)?, maximum)
}

pub(super) fn display_name(uri: &str) -> Result<String, String> {
    let documents = DOCUMENTS.get().ok_or(UNAVAILABLE)?;
    let mut env = documents.vm.attach_current_thread().map_err(|_| UNAVAILABLE)?;
    let name = env.with_local_frame(4, |env| -> jni::errors::Result<String> {
        let uri = env.new_string(uri)?;
        let name = JString::from(env.call_method(
            documents.helper.as_obj(),
            "displayName",
            "(Ljava/lang/String;)Ljava/lang/String;",
            &[JValue::Object(uri.as_ref())],
        )?.l()?);
        let name = env.get_string(&name)?;
        Ok(name.into())
    });
    if name.is_err() {
        let _ = env.exception_clear();
    }
    name.map_err(|_| READ_FAILED.into())
}

pub(super) fn read_sensitive(
    uri: &str,
    maximum: usize,
) -> Result<zeroize::Zeroizing<Vec<u8>>, String> {
    super::read_sensitive_bounded(open_read(uri, maximum)?, maximum)
}

pub(super) fn write(uri: &str, bytes: &[u8]) -> Result<(), String> {
    let documents = DOCUMENTS.get().ok_or(UNAVAILABLE)?;
    let mut env = documents.vm.attach_current_thread().map_err(|_| UNAVAILABLE)?;
    let result = env.with_local_frame(8, |env| -> jni::errors::Result<_> {
        let uri = env.new_string(uri)?;
        let descriptor = env
            .call_method(
                documents.helper.as_obj(),
                "openNewContent",
                OPEN_NEW_SIGNATURE,
                &[JValue::Object(uri.as_ref())],
            )?
            .l()?;
        if descriptor.is_null() {
            return Ok(Err(WriteFailure::Untouched));
        }

        // Detaching the provider's descriptor would notify it before writing.
        // Only the duplicate moves into Rust; drop it before closing the provider's handle.
        let written = (|| {
            let fd = env
                .call_method(&descriptor, "getFd", "()I", &[])
                .and_then(|value| value.i())
                .map_err(|_| WriteFailure::Untouched)?;
            if fd < 0 {
                return Err(WriteFailure::Untouched);
            }
            // The Java descriptor keeps its fd valid until the close below.
            let owned = unsafe { BorrowedFd::borrow_raw(fd) }
                .try_clone_to_owned()
                .map_err(|_| WriteFailure::Untouched)?;
            super::write_empty_file(&mut File::from(owned), bytes)
        })();
        let written = written.and_then(|()| {
            env.call_method(&descriptor, "canDetectErrors", "()Z", &[])
                .and_then(|value| value.z())
                .and_then(|reliable| {
                    if reliable {
                        env.call_method(&descriptor, "checkError", "()V", &[])?;
                    }
                    Ok(())
                })
                .map_err(|_| WriteFailure::Unconfirmed)
        });
        if written.is_err() {
            let _ = env.exception_clear();
        }
        let closed = if written == Err(WriteFailure::Unconfirmed) {
            match env.new_string(WRITE_FAILED) {
                Ok(message) => env.call_method(
                    &descriptor,
                    "closeWithError",
                    "(Ljava/lang/String;)V",
                    &[JValue::Object(message.as_ref())],
                ),
                Err(_) => {
                    let _ = env.exception_clear();
                    env.call_method(&descriptor, "close", "()V", &[])
                }
            }
        } else {
            env.call_method(&descriptor, "close", "()V", &[])
        };
        if closed.is_err() {
            let _ = env.exception_clear();
        }
        Ok(written.and_then(|()| {
            closed.map(|_| ()).map_err(|_| WriteFailure::Unconfirmed)
        }))
    });
    match result {
        Ok(Ok(())) => Ok(()),
        Ok(Err(WriteFailure::Unconfirmed)) => Err(WRITE_UNCONFIRMED.into()),
        Ok(Err(WriteFailure::Untouched)) => Err(WRITE_FAILED.into()),
        Err(_) => {
            let _ = env.exception_clear();
            Err(WRITE_FAILED.into())
        }
    }
}

/// The helper retains only an application ContentResolver, never Activity or
/// WebView. There is no JavaScript command or package-sized byte[] allocation.
#[no_mangle]
pub extern "system" fn Java_com_nvshen_keystore_KeystorePlugin_installDocuments(
    mut env: JNIEnv<'_>,
    _this: JObject<'_>,
    helper: JObject<'_>,
) -> jboolean {
    let installed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if initialized() {
            return Ok::<(), jni::errors::Error>(());
        }
        if helper.is_null() {
            return Err(jni::errors::Error::NullPtr("Migration document provider"));
        }
        let class = env.get_object_class(&helper)?;
        env.get_method_id(&class, "openReadContent", "(Ljava/lang/String;)I")?;
        env.get_method_id(&class, "openNewContent", OPEN_NEW_SIGNATURE)?;
        env.get_method_id(
            &class,
            "displayName",
            "(Ljava/lang/String;)Ljava/lang/String;",
        )?;
        let documents = Documents {
            vm: env.get_java_vm()?,
            helper: env.new_global_ref(helper)?,
        };
        let _ = DOCUMENTS.set(documents);
        Ok(())
    }));
    if matches!(installed, Ok(Ok(()))) {
        JNI_TRUE
    } else {
        let _ = env.exception_clear();
        JNI_FALSE
    }
}
