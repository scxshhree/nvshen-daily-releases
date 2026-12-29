//! The first validated document pins its source; CURRENT still reads exact bytes.
use super::*;

pub(crate) struct ImportedSettings {
    store: Store,
    revision: String,
    source: PathBuf,
}

impl Store {
    pub(crate) fn original_stonedun_import(&self, revision: &str) -> Result<ImportedSettings> {
        let (saved, source) = self.task_admission(Some(revision))?;
        if saved.revision.as_deref() != Some(revision) {
            return Err(storage_error());
        }
        let owner = ImportedSettings {
            store: self.clone(),
            revision: revision.into(),
            source: source.ok_or("Original stonedun import source is unavailable")?,
        };
        owner.recheck()?;
        Ok(owner)
    }
}

impl ImportedSettings {
    pub(crate) fn source(&self) -> &Path { &self.source }
    #[cfg(test)]
    pub(crate) fn revision(&self) -> &str { &self.revision }

    pub(crate) fn recheck(&self) -> Result<()> {
        let raw = read(&self.store.path)?.ok_or_else(storage_error)?;
        if digest(&raw) != self.revision {
            return Err("Original stonedun imported settings changed".into());
        }
        Ok(())
    }
}

#[cfg(test)]
std::thread_local! {
    static DECODE_COUNT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
pub(super) fn decoded_document() {
    DECODE_COUNT.with(|count| count.set(count.get() + 1));
}

#[cfg(test)]
pub(super) fn reset_decoded_documents() {
    DECODE_COUNT.with(|count| count.set(0));
}

#[cfg(test)]
pub(super) fn decoded_documents() -> usize {
    DECODE_COUNT.with(std::cell::Cell::get)
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    fn fixture() -> (tempfile::TempDir, Store, String) {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("source");
        fs::create_dir(&source).unwrap();
        fs::write(source.join("task_params.json"), br#"{"stonedun":{"max_sweep":2}}"#).unwrap();
        let store = Store::new(root.path().join("settings.protected"));
        let saved = store.import_folder(None, &source).unwrap();
        (root, store, saved.revision.unwrap())
    }

    #[test]
    fn stonedun22_import_owner_validates_once_and_keeps_current_byte_checks_without_decode() {
        let (_root, store, revision) = fixture();
        DECODE_COUNT.with(|count| count.set(0));
        let owner = store.original_stonedun_import(&revision).unwrap();
        assert_eq!(DECODE_COUNT.with(std::cell::Cell::get), 1);
        let raw = fs::read(&store.path).unwrap();
        let source = owner.source().to_owned();
        DECODE_COUNT.with(|count| count.set(0));
        for _ in 0..8 { owner.recheck().unwrap(); }
        assert_eq!(DECODE_COUNT.with(std::cell::Cell::get), 0);
        assert_eq!(owner.revision(), revision);
        assert_eq!(owner.source(), source);
        assert_eq!(fs::read(&store.path).unwrap(), raw);

        store.save_task(Some(&revision), "stonedun", json!({"max_sweep":1})).unwrap();
        let changed = fs::read(&store.path).unwrap();
        assert_ne!(changed, raw);
        DECODE_COUNT.with(|count| count.set(0));
        assert!(owner.recheck().is_err());
        assert_eq!(DECODE_COUNT.with(std::cell::Cell::get), 0);
        assert_eq!(fs::read(&store.path).unwrap(), changed);
    }

    #[test]
    fn stonedun22_import_owner_missing_or_corrupt_current_is_not_reloaded_or_restored() {
        let (_root, store, revision) = fixture();
        let owner = store.original_stonedun_import(&revision).unwrap();
        fs::write(&store.path, b"changed-protected-source").unwrap();
        DECODE_COUNT.with(|count| count.set(0));
        assert!(owner.recheck().is_err());
        assert_eq!(DECODE_COUNT.with(std::cell::Cell::get), 0);
        assert_eq!(fs::read(&store.path).unwrap(), b"changed-protected-source");
        fs::remove_file(&store.path).unwrap();
        assert!(owner.recheck().is_err());
        assert!(!store.path.exists());
        assert!(store.original_stonedun_import(&revision).is_err());
    }
}
