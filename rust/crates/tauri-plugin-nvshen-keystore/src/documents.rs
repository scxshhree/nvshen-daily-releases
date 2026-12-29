//! Native-only IO for documents selected by the host's system file dialog.
//!
//! The migration API accepts ciphertext. The generic output API also serves
//! explicit plain-text exports; no JavaScript command can select a URI here.

pub const MAX_PACKAGE_BYTES: usize = 256 * 1024 * 1024;
const UNAVAILABLE: &str = "Android migration document provider unavailable";
#[cfg(any(target_os = "android", test))]
const READ_FAILED: &str = "Android migration document read failed";
#[cfg(target_os = "android")]
const WRITE_FAILED: &str = "Android migration document write failed";
#[cfg(target_os = "android")]
const WRITE_UNCONFIRMED: &str = "Android document write was not confirmed; check the new document before using it";

#[cfg(any(target_os = "android", test))]
fn read_bounded(input: impl std::io::Read, maximum: usize) -> Result<Vec<u8>, String> {
    use std::io::Read;
    if maximum == 0 || maximum > MAX_PACKAGE_BYTES {
        return Err(READ_FAILED.into());
    }
    let mut bytes = Vec::with_capacity(maximum.min(8192));
    input
        .take(maximum as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| READ_FAILED)?;
    if bytes.len() > maximum {
        return Err(READ_FAILED.into());
    }
    Ok(bytes)
}

#[cfg(any(target_os = "android", test))]
fn read_sensitive_bounded(
    mut input: impl std::io::Read,
    maximum: usize,
) -> Result<zeroize::Zeroizing<Vec<u8>>, String> {
    if maximum == 0 || maximum > MAX_PACKAGE_BYTES {
        return Err(READ_FAILED.into());
    }
    // Reserve once, including one overflow byte, so password bytes never
    // leave an unwiped allocation when the input grows.
    let mut bytes = zeroize::Zeroizing::new(Vec::new());
    bytes.try_reserve_exact(maximum + 1).map_err(|_| READ_FAILED)?;
    bytes.resize(maximum + 1, 0);
    let mut len = 0;
    while len <= maximum {
        match input.read(&mut bytes[len..]) {
            Ok(0) => {
                bytes.truncate(len);
                return Ok(bytes);
            }
            Ok(count) => len += count,
            Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return Err(READ_FAILED.into()),
        }
    }
    Err(READ_FAILED.into())
}

#[cfg(any(target_os = "android", test))]
#[derive(Debug, PartialEq, Eq)]
enum WriteFailure {
    Untouched,
    Unconfirmed,
}

#[cfg(any(target_os = "android", test))]
fn write_empty_file(file: &mut std::fs::File, bytes: &[u8]) -> Result<(), WriteFailure> {
    use std::io::{Seek, SeekFrom, Write};
    let before = file.metadata().map_err(|_| WriteFailure::Untouched)?;
    if !before.is_file() || before.len() != 0 || bytes.is_empty() {
        return Err(WriteFailure::Untouched);
    }
    file.seek(SeekFrom::Start(0))
        .map_err(|_| WriteFailure::Untouched)?;
    file.write_all(bytes).map_err(|_| WriteFailure::Unconfirmed)?;
    file.sync_all().map_err(|_| WriteFailure::Unconfirmed)?;
    let after = file.metadata().map_err(|_| WriteFailure::Unconfirmed)?;
    if after.len() != bytes.len() as u64 {
        return Err(WriteFailure::Unconfirmed);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if before.dev() != after.dev() || before.ino() != after.ino() {
            return Err(WriteFailure::Unconfirmed);
        }
    }
    Ok(())
}

fn validate(uri: &str, maximum: usize) -> Result<(), String> {
    if maximum == 0 || maximum > MAX_PACKAGE_BYTES {
        return Err("Migration document size limit is invalid".into());
    }
    let tail = uri
        .strip_prefix("content://")
        .ok_or("Migration document must use an Android content URI")?;
    let authority = tail.split(['/', '?', '#']).next().unwrap_or_default();
    if uri.len() > 8192
        || uri.chars().any(char::is_control)
        || uri.contains('#')
        || authority.is_empty()
        || !authority
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
    {
        return Err("Migration document content URI is invalid".into());
    }
    Ok(())
}

/// Read ciphertext to EOF through ContentResolver, including providers without
/// a declared size. Only its descriptor crosses JNI; package bytes remain in
/// Rust memory, avoiding a second package-sized Android Java heap allocation.
pub fn read_content(uri: &str, maximum: usize) -> Result<Vec<u8>, String> {
    validate(uri, maximum)?;
    #[cfg(target_os = "android")]
    return android::read(uri, maximum);
    #[cfg(not(target_os = "android"))]
    Err(UNAVAILABLE.into())
}

/// Open only the APK chosen by the native file picker. ZIP parsing stays in
/// Rust and seeks to the few SDK entries instead of copying the whole game.
pub fn open_sdk_archive(uri: &str) -> Result<std::fs::File, String> {
    validate(uri, 1)?;
    #[cfg(target_os = "android")]
    return android::open_read(uri, 1024 * 1024 * 1024);
    #[cfg(not(target_os = "android"))]
    Err(UNAVAILABLE.into())
}

/// Read a selected account document and its provider-reported file name.
/// Credentials do not pass through Java, the WebView, or a temporary file.
#[cfg(target_os = "android")]
pub fn read_account_import(
    uri: &str,
    maximum: usize,
) -> Result<(String, zeroize::Zeroizing<Vec<u8>>), String> {
    validate(uri, maximum)?;
    let name = android::display_name(uri)?;
    let bytes = android::read_sensitive(uri, maximum)?;
    Ok((name, bytes))
}

/// Write ciphertext to a document returned by ACTION_CREATE_DOCUMENT. The
/// provider opens it without truncation; a nonempty descriptor is rejected.
pub fn write_new_content(uri: &str, sealed: &[u8], maximum: usize) -> Result<(), String> {
    write_new_document(uri, sealed, maximum)
}

/// Write host-owned bytes to an empty descriptor from the native Save dialog.
pub fn write_new_document(uri: &str, bytes: &[u8], maximum: usize) -> Result<(), String> {
    validate(uri, maximum)?;
    if bytes.is_empty() || bytes.len() > maximum {
        return Err("Document exceeds the selected size limit".into());
    }
    #[cfg(target_os = "android")]
    return android::write(uri, bytes);
    #[cfg(not(target_os = "android"))]
    Err(UNAVAILABLE.into())
}

#[cfg(target_os = "android")]
mod android;

#[cfg(target_os = "android")]
pub(super) fn retain_native_entry() {
    android::retain_native_entry();
}

#[cfg(target_os = "android")]
pub(super) fn initialized() -> bool {
    android::initialized()
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TestFile(std::path::PathBuf);
    impl TestFile {
        fn new() -> Self {
            static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
            let stamp = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let path = std::env::temp_dir().join(format!(
                "nvshen-document-{}-{stamp}-{}",
                std::process::id(),
                NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            ));
            std::fs::OpenOptions::new()
                .create_new(true)
                .write(true)
                .open(&path)
                .unwrap();
            Self(path)
        }
    }
    impl Drop for TestFile {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    #[test]
    fn bounded_stream_reads_to_eof_and_rejects_one_excess_byte() {
        use std::io::{Cursor, Read};
        struct Short {
            source: Cursor<Vec<u8>>,
        }
        impl Read for Short {
            fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
                let count = out.len().min(1);
                self.source.read(&mut out[..count])
            }
        }
        assert_eq!(
            read_bounded(
                Short {
                    source: Cursor::new(vec![1, 2, 3, 4])
                },
                4
            )
            .unwrap(),
            vec![1, 2, 3, 4]
        );
        assert!(read_bounded(Cursor::new(vec![1, 2, 3, 4, 5]), 4).is_err());
        assert_eq!(
            read_bounded(Cursor::new(Vec::<u8>::new()), 4).unwrap(),
            Vec::<u8>::new()
        );
    }

    #[test]
    fn sensitive_stream_preserves_exact_bytes_but_rejects_partial_and_oversized_input() {
        use std::io::{self, Cursor, Read};

        struct Stream {
            steps: usize,
            fail: bool,
        }
        impl Read for Stream {
            fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
                self.steps += 1;
                match self.steps {
                    1 => Err(io::ErrorKind::Interrupted.into()),
                    2 | 3 => {
                        out[0] = self.steps as u8;
                        Ok(1)
                    }
                    _ if self.fail => Err(io::ErrorKind::BrokenPipe.into()),
                    _ => Ok(0),
                }
            }
        }

        let exact = Stream {
            steps: 0,
            fail: false,
        };
        assert_eq!(read_sensitive_bounded(exact, 2).unwrap().as_slice(), &[2, 3]);
        let broken = Stream {
            steps: 0,
            fail: true,
        };
        assert!(read_sensitive_bounded(broken, 2).is_err());
        assert!(read_sensitive_bounded(Cursor::new([1, 2, 3]), 2).is_err());
        assert!(read_sensitive_bounded(io::empty(), 2).unwrap().is_empty());
        assert!(read_sensitive_bounded(io::empty(), 0).is_err());
    }

    #[test]
    fn descriptor_write_preserves_nonempty_file_and_writes_empty_file() {
        let fixture = TestFile::new();
        let mut file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(&fixture.0)
            .unwrap();
        write_empty_file(&mut file, &[78, 86, 0, 255]).unwrap();
        assert_eq!(std::fs::read(&fixture.0).unwrap(), vec![78, 86, 0, 255]);
        assert_eq!(write_empty_file(&mut file, &[7]), Err(WriteFailure::Untouched));
        assert_eq!(std::fs::read(&fixture.0).unwrap(), vec![78, 86, 0, 255]);
    }

    #[test]
    fn readonly_destination_failure_does_not_change_bytes() {
        let fixture = TestFile::new();
        let mut file = std::fs::File::open(&fixture.0).unwrap();
        assert_eq!(write_empty_file(&mut file, &[7]), Err(WriteFailure::Unconfirmed));
        assert_eq!(std::fs::read(&fixture.0).unwrap(), Vec::<u8>::new());
    }

    #[test]
    fn content_uri_is_not_a_windows_android_or_file_path() {
        for uri in [
            "G:\\export.nvtransfer",
            "/data/user/0/private",
            "file:///tmp/export",
            "https://host/file",
            "content:///file",
            "content://user@provider/file",
            "content://provider/file#fragment",
            "content://provider/file\n",
            "content://provider:80/file",
            "CONTENT://provider/file",
        ] {
            assert!(
                validate(uri, MAX_PACKAGE_BYTES).is_err(),
                "accepted {uri:?}"
            );
        }
        assert!(validate(
            "content://com.android.externalstorage.documents/document/primary%3Aexport.nvtransfer",
            MAX_PACKAGE_BYTES
        )
        .is_ok());
        assert!(validate("content://provider/document/%E4%B8%AD%E6%96%87?query=1", 1).is_ok());
    }

    #[test]
    fn size_limits_fail_before_provider_access() {
        assert!(validate("content://provider/file", 0).is_err());
        assert!(validate("content://provider/file", MAX_PACKAGE_BYTES + 1).is_err());
        assert!(write_new_content("content://provider/file", &[], 4).is_err());
        assert!(write_new_content("content://provider/file", &[1, 2, 3, 4, 5], 4).is_err());
    }

    #[cfg(not(target_os = "android"))]
    #[test]
    fn desktop_never_interprets_content_uri_as_filesystem_path() {
        assert_eq!(
            read_content("content://provider/file", 4).unwrap_err(),
            UNAVAILABLE
        );
        assert_eq!(
            write_new_content("content://provider/file", &[1], 4).unwrap_err(),
            UNAVAILABLE
        );
    }
}
