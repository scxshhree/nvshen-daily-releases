//! Password-authenticated device transfer. Portable secrets never leave native memory.
use std::collections::BTreeMap;
use zeroize::Zeroizing;
pub mod envelope;
pub mod generation;
mod files;
mod transfer;
pub use transfer::{
    export, export_scoped, export_with_publication_guard, import, import_return, import_scoped,
    import_prepared_scoped, import_with_publication_guard, prepare_import, PreparedImport, TransferSummary,
};
pub use files::android_package_data_entry;
#[cfg(target_os = "android")]
pub use files::initialize_sqlite_open_diagnostics;
pub(crate) use files::{Captured, Entry, Kind};
#[cfg(windows)]
pub(crate) use transfer::StoreLocks;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DataScope {
    DedicatedDirectory,
    LegacyAndroidPackage,
}

pub const MAX_PACKAGE_BYTES: usize = 256 * 1024 * 1024;
// Expanded source and ciphertext are distinct bounds. Each leaf remains <=256MiB.
pub(crate) const MAX_EXPANDED_BYTES:usize=1024*1024*1024;
pub(crate) const MAX_FILE_BYTES:usize=256*1024*1024;
pub(crate) const MAX_FILES: usize = 10000;
pub(crate) fn invalid() -> String { "迁移包验证失败，原有数据未替换".into() }
pub(crate) fn storage() -> String { "迁移数据正在使用、已变化或目录不可用，原有数据未替换".into() }
pub(crate) fn hash(raw: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    format!("{:x}", Sha256::digest(raw))
}

/// Keys are exact original ciphertext digests. This type has no Debug/Serialize/IPC surface.
#[derive(Default)]
pub struct SecretVault { values: BTreeMap<String, Zeroizing<Vec<u8>>> }
impl SecretVault {
    pub fn capture(&mut self, ciphertext: &str) -> Result<(), String> {
        self.capture_validated(ciphertext, |_| Ok(()))
    }
    pub(crate) fn capture_validated(
        &mut self,
        ciphertext: &str,
        validate: impl FnOnce(&[u8]) -> Result<(), String>,
    ) -> Result<(), String> {
        let key = hash(ciphertext.as_bytes());
        let raw = crate::credentials::unprotect(ciphertext).map_err(|_| invalid())?;
        validate(&raw)?;
        if let Some(previous) = self.values.get(&key) {
            if previous.as_slice() != raw.as_slice() { return Err(invalid()); }
        } else { self.values.insert(key, raw); }
        Ok(())
    }
    pub fn plain(&self, ciphertext: &str) -> Result<&[u8], String> {
        self.plain_if_present(ciphertext).ok_or_else(invalid)
    }
    pub(crate) fn plain_if_present(&self, ciphertext: &str) -> Option<&[u8]> {
        self.values
            .get(&hash(ciphertext.as_bytes()))
            .map(|v| v.as_slice())
    }
    pub fn reprotect(&self, ciphertext: &str) -> Result<String, String> {
        crate::credentials::protect(self.plain(ciphertext)?).map_err(|_| invalid())
    }
    pub(crate) fn into_entries(self) -> Vec<Entry> {
        self.values.into_iter().map(|(key,raw)| Entry {path:format!("secrets/{key}"),kind:Kind::Secret,raw}).collect()
    }
    pub(crate) fn take_entries(entries: &mut Vec<Entry>) -> Result<Self, String> {
        let mut values = BTreeMap::new(); let mut kept = Vec::new();
        for entry in entries.drain(..) {
            if entry.kind == Kind::Secret {
                let key=entry.path.strip_prefix("secrets/").filter(|key|key.len()==64&&key.bytes().all(|b|b.is_ascii_hexdigit())).ok_or_else(invalid)?.to_owned();
                if entry.raw.len()>4*1024*1024 || values.insert(key,entry.raw).is_some() { return Err(invalid()); }
            } else { kept.push(entry); }
        }
        *entries=kept; Ok(Self {values})
    }
}

#[cfg(test)]
mod tests;
