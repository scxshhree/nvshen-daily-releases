//! Reuse the source identity captured at import, never adopt a replacement.
use super::{source_files as files, *};
use files::{
    Directory, FenceFile, FileId, FileMark, SourceFile, MAX_CARETAKER, MAX_CARETAKER_LOCK,
};

pub(crate) const BACKFILL_MARK_FIELD: &str = "nvshen_tauri_legacy_caretaker_backfill";

type OriginalConfigs = BTreeMap<String, Option<SourceFile>>;

#[cfg(windows)]
fn capture_configs(
    proof: &stonedun::ImportProof,
    directory: &Directory,
) -> Result<OriginalConfigs> {
    let configs = files::CONFIGS
        .into_iter()
        .map(|leaf| {
            SourceFile::capture(&directory.path().join(leaf), MAX_BYTES as u64)
                .map(|file| (leaf.into(), file))
        })
        .collect::<Result<OriginalConfigs>>()?;
    check_configs(proof, directory, &configs)?;
    Ok(configs)
}

#[cfg(windows)]
fn check_configs(
    proof: &stonedun::ImportProof,
    directory: &Directory,
    configs: &OriginalConfigs,
) -> Result<()> {
    proof.check_config_files(directory, configs).map_err(|_| changed())?;
    files::absent(&directory.path().join("settings_restore.pending.json"))?;
    for (leaf, file) in configs {
        files::recheck_file(&directory.path().join(leaf), file.as_ref())?;
    }
    Ok(())
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Mark {
    folder: PathBuf,
    directory: FileId,
    lock: FileMark,
    state: FileMark,
}

impl Mark {
    pub(super) fn new(folder: PathBuf, directory: FileId, lock: FileMark, state: FileMark) -> Self {
        Self {
            folder,
            directory,
            lock,
            state,
        }
    }

    fn proof(settings: &Path, source: &Path) -> Result<Option<stonedun::ImportProof>> {
        let raw = read(settings)?;
        let document = decode(raw.as_deref().map(Vec::as_slice))?;
        if document.local_workspace.is_some() || document.legacy_source.as_deref() != Some(source) {
            return Ok(None);
        }
        Ok(document.stonedun_import)
    }

    pub(crate) fn load(settings: &Path, source: &Path) -> Result<Option<Self>> {
        match Self::proof(settings, source)? {
            Some(proof) => proof.caretaker_source(source),
            None => Ok(None),
        }
    }

    pub(crate) fn load_for_runtime(settings: &Path, source: &Path, state: &Value) -> Result<Option<Self>> {
        let Some(proof) = Self::proof(settings, source)? else {
            return Ok(None);
        };
        let original = proof.caretaker_source(source)?;
        #[cfg(windows)]
        if original.is_none() {
            if let (Some(expected), Some(saved)) =
                (proof.caretaker_backfill_directory(source)?, state.get(BACKFILL_MARK_FIELD))
            {
                let mark: Self = serde_json::from_value(saved.clone()).map_err(|_| changed())?;
                mark.checked()?;
                if mark.folder == source && &mark.directory == expected {
                    return Ok(Some(mark));
                }
            }
        }
        #[cfg(not(windows))]
        let _ = state;
        Ok(original)
    }

    #[cfg(windows)]
    pub(crate) fn backfill_available(settings: &Path, source: &Path) -> Result<bool> {
        let Some(proof) = Self::proof(settings, source)? else {
            return Ok(false);
        };
        if proof.caretaker_source(source)?.is_some() {
            return Ok(true);
        }
        let Some(expected) = proof.caretaker_backfill_directory(source)? else {
            return Ok(false);
        };
        let Some(directory) = Directory::optional(source)? else {
            return Ok(false);
        };
        if directory.id() != expected {
            return Ok(false);
        }
        if capture_configs(&proof, &directory).is_err() {
            return Ok(false);
        }
        for (leaf, maximum) in [
            ("unattended.lock", MAX_CARETAKER_LOCK),
            ("unattended.json", MAX_CARETAKER),
        ] {
            let path = source.join(leaf);
            files::path_check(&path)?;
            match fs::symlink_metadata(path) {
                Ok(meta) if meta.is_file() && meta.len() <= maximum => {}
                Ok(_) => return Ok(false),
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(false),
                Err(_) => return Err(changed()),
            }
        }
        directory.recheck()?;
        Ok(true)
    }

    #[cfg(windows)]
    pub(crate) fn capture_backfill(settings: PathBuf, source: &Path) -> Result<Pin> {
        let proof = Self::proof(&settings, source)?.ok_or_else(changed)?;
        if let Some(mark) = proof.caretaker_source(source)? {
            return mark.capture(settings);
        }
        let expected = proof.caretaker_backfill_directory(source)?.ok_or_else(changed)?;
        let directory = Directory::capture(source)?;
        if directory.id() != expected {
            return Err(changed());
        }
        let lock = SourceFile::capture(&source.join("unattended.lock"), MAX_CARETAKER_LOCK)?
            .ok_or_else(changed)?;
        lock.hold_shared_lock()?;
        let configs = capture_configs(&proof, &directory)?;
        let state_path = source.join("unattended.json");
        let captured = FenceFile::capture(&state_path, MAX_CARETAKER)?.ok_or_else(changed)?;
        let state = FenceFile::seal(&state_path, captured.mark())?;
        let mark = Self::new(source.into(), expected.clone(), lock.mark().clone(), state.mark().clone());
        let pin = Pin { mark, settings, directory, lock, state, configs: Some(configs) };
        pin.current()?;
        Ok(pin)
    }

    pub(crate) fn checked(&self) -> Result<()> {
        if self.folder.as_os_str().is_empty()
            || !self.lock.bounded(MAX_CARETAKER_LOCK)
            || !self.state.bounded(MAX_CARETAKER)
        {
            return Err(changed());
        }
        Ok(())
    }

    pub(crate) fn capture(&self, settings: PathBuf) -> Result<Pin> {
        self.capture_pin(settings, |_| Ok(None))
    }

    pub(crate) fn capture_for_runtime(&self, settings: PathBuf) -> Result<Pin> {
        #[cfg(windows)]
        if Self::load(&settings, &self.folder)?.as_ref() != Some(self) {
            let proof = Self::proof(&settings, &self.folder)?.ok_or_else(changed)?;
            if proof.caretaker_backfill_directory(&self.folder)? != Some(&self.directory) {
                return Err(changed());
            }
            return self.capture_pin(settings, |directory| capture_configs(&proof, directory).map(Some));
        }
        self.capture(settings)
    }

    fn capture_pin(
        &self,
        settings: PathBuf,
        configs: impl FnOnce(&Directory) -> Result<Option<OriginalConfigs>>,
    ) -> Result<Pin> {
        self.checked()?;
        // Journal history can describe a source path from another platform.
        if !self.folder.is_absolute() {
            return Err(changed());
        }
        let directory = Directory::capture(&self.folder)?;
        let lock = SourceFile::capture(&self.folder.join("unattended.lock"), MAX_CARETAKER_LOCK)?
            .ok_or_else(changed)?;
        if directory.id() != &self.directory || lock.mark() != &self.lock {
            return Err(changed());
        }
        lock.hold_shared_lock()?;
        let configs = configs(&directory)?;
        let state = FenceFile::seal(&self.folder.join("unattended.json"), &self.state)?;
        let value = Pin {
            mark: self.clone(),
            settings,
            directory,
            lock,
            state,
            configs,
        };
        value.current()?;
        Ok(value)
    }
}

fn changed() -> String {
    "旧版托管来源已变化，保留原暂停项".into()
}

pub(crate) struct Pin {
    mark: Mark,
    settings: PathBuf,
    directory: Directory,
    lock: SourceFile,
    state: FenceFile,
    configs: Option<OriginalConfigs>,
}

impl Pin {
    pub(crate) fn folder(&self) -> &Path {
        &self.mark.folder
    }

    pub(crate) fn state(&self) -> Result<Value> {
        let value = files::legacy_caretaker_state(&self.state.reader()?)?;
        self.current()?;
        Ok(value)
    }

    #[cfg(windows)]
    pub(crate) fn backfill_state(&self) -> Result<Value> {
        let mut state = self.state()?;
        if self.configs.is_some() {
            // Keep the old runtime document shape so a previous release can
            // still read the ledger and preserve all original role records.
            let fields = state.as_object_mut().ok_or_else(changed)?;
            if fields.contains_key(BACKFILL_MARK_FIELD) {
                return Err(changed());
            }
            fields.insert(BACKFILL_MARK_FIELD.into(), serde_json::to_value(&self.mark).map_err(|_| changed())?);
        }
        Ok(state)
    }

    pub(crate) fn current(&self) -> Result<()> {
        let proof = Mark::proof(&self.settings, self.folder())?.ok_or_else(changed)?;
        self.directory.recheck()?;
        if let Some(configs) = &self.configs {
            #[cfg(windows)]
            {
                if proof.caretaker_backfill_directory(self.folder())? != Some(&self.mark.directory) {
                    return Err(changed());
                }
                check_configs(&proof, &self.directory, configs)?;
            }
            #[cfg(not(windows))]
            {
                let _ = configs;
                return Err(changed());
            }
        } else if proof.caretaker_source(self.folder())?.as_ref() != Some(&self.mark) {
            return Err(changed());
        }
        self.lock.recheck()?;
        self.state.recheck_sealed()?;
        self.directory.recheck()
    }
}

#[cfg(all(test, windows))]
pub(crate) fn omit_caretaker_proof_for_test(path: &Path, expected: &str) -> Result<Snapshot> {
    Store::new(path.to_owned()).update(Some(expected), |doc| {
        let proof = doc.stonedun_import.as_ref().ok_or_else(changed)?;
        doc.stonedun_import = Some(proof.without_caretaker_for_test());
        Ok(())
    })
}
