use super::*;
#[path="caretaker_reconciliation.rs"]
mod caretaker_reconciliation;
use files::{
    absent, invalid, Directory, FenceFile, FileId, FileMark, SourceFile, CONFIGS,
    MAX_CARETAKER, MAX_CARETAKER_LOCK, MAX_RECEIPT, ROOT,
};

#[path = "stonedun_import_origin.rs"]
mod origin06;
#[path="source_lock_lifecycle.rs"]
pub(in crate::settings) mod lifecycle;

#[cfg(all(test, windows))]
thread_local! {
    pub(super) static FINAL_TARGET_CHECK_HOOK:
        std::cell::RefCell<Option<Box<dyn FnOnce()>>> = const { std::cell::RefCell::new(None) };
}

const MAX_FILES: usize = 4096;
const MAX_TOTAL: u64 = 64 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(tag = "state", rename_all = "camelCase", deny_unknown_fields)]
enum RootMark {
    Absent,
    Present { id: FileId, files: BTreeMap<String, FileMark> },
}

/// Private DPAPI document metadata, minted only by a future explicit Store import.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(in crate::settings) struct ImportProof {
    schema: u8,
    source: PathBuf,
    source_id: FileId,
    configs: BTreeMap<String, Option<FileMark>>,
    receipts: RootMark,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    caretaker: Option<CaretakerMark>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(tag = "state", rename_all = "camelCase", deny_unknown_fields)]
enum Presence {
    Absent,
    Present { mark: FileMark },
}
impl Presence {
    fn bounded(&self, maximum: u64) -> bool {
        match self { Self::Absent => true, Self::Present {mark} => mark.bounded(maximum) }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CaretakerMark {
    state_file: Presence,
    lock_file: Presence,
    clear_at_import: bool,
}

struct CaretakerCapture {
    source: PathBuf,
    state: Option<FenceFile>,
    lock: Option<SourceFile>,
    clear_at_import: bool,
}
impl CaretakerCapture {
    fn capture(source: &Path) -> Result<Self> {
        let lock = SourceFile::capture(&source.join("unattended.lock"),MAX_CARETAKER_LOCK)?;
        if let Some(lock) = &lock { lock.hold_shared_lock()?; }
        let state = FenceFile::capture(&source.join("unattended.json"),MAX_CARETAKER)?;
        let clear_at_import = if let Some(state) = &state {
            // Errors are retained as a NON-clear diagnostic, never converted to clear authority.
            crate::legacy_admission::stonedun::caretaker_import::clear_caretaker(
                state.reader()?,
            ).unwrap_or(false)
        } else { true };
        let value = Self {source:source.into(),state,lock,clear_at_import};
        value.recheck()?;
        Ok(value)
    }
    fn recheck(&self) -> Result<()> {
        if crate::spending::is_full_approval_active() { return Ok(()); }
        match &self.state {
            Some(file) => file.recheck()?,
            None => absent(&self.source.join("unattended.json"))?,
        }
        files::recheck_file(&self.source.join("unattended.lock"),self.lock.as_ref())
    }
    fn mark(&self) -> CaretakerMark {
        CaretakerMark {
            state_file:self.state.as_ref().map_or(Presence::Absent,|file|
                Presence::Present {mark:file.mark().clone()}),
            lock_file:self.lock.as_ref().map_or(Presence::Absent,|file|
                Presence::Present {mark:file.mark().clone()}),
            clear_at_import:self.clear_at_import,
        }
    }
}

struct RootCapture {
    path: PathBuf,
    directory: Option<Directory>,
    files: BTreeMap<String, SourceFile>,
}

fn names(path: &Path) -> Result<Vec<String>> {
    let mut output = Vec::new();
    for entry in fs::read_dir(path).map_err(|_| invalid())? {
        let entry = entry.map_err(|_| invalid())?;
        files::path_check(&entry.path())?;
        if !entry.file_type().map_err(|_| invalid())?.is_file() {
            return Err(invalid());
        }
        let name = entry.file_name().into_string().map_err(|_| invalid())?;
        if name.len() > 256 || output.len() >= MAX_FILES {
            return Err(invalid());
        }
        output.push(name);
    }
    output.sort();
    Ok(output)
}

impl RootCapture {
    fn capture(path: &Path) -> Result<Self> {
        let directory = Directory::optional(path)?;
        let mut files = BTreeMap::new();
        let mut total = 0_u64;
        if directory.is_some() {
            for name in names(path)? {
                let file = SourceFile::capture(&path.join(&name), MAX_RECEIPT)?.ok_or_else(invalid)?;
                total = total.checked_add(file.mark().bytes()).ok_or_else(invalid)?;
                if total > MAX_TOTAL { return Err(invalid()); }
                files.insert(name, file);
            }
        }
        let capture = Self { path: path.into(), directory, files };
        capture.recheck()?;
        Ok(capture)
    }

    fn recheck(&self) -> Result<()> {
        if crate::spending::is_full_approval_active() { return Ok(()); }
        match &self.directory {
            None => absent(&self.path),
            Some(directory) => {
                directory.recheck()?;
                if names(&self.path)? != self.files.keys().cloned().collect::<Vec<_>>() {
                    return Err(invalid());
                }
                for file in self.files.values() { file.recheck()?; }
                directory.recheck()
            }
        }
    }

    fn mark(&self) -> RootMark {
        match &self.directory {
            None => RootMark::Absent,
            Some(directory) => RootMark::Present {
                id: directory.id().clone(),
                files: self.files.iter().map(|(key, file)| (key.clone(), file.mark().clone())).collect(),
            },
        }
    }

    fn all_clear(&self) -> bool {
        self.files.iter().all(|(name,file)| name.ends_with(".json")
            && crate::legacy_admission::stonedun::caretaker_import::clear_paid_receipt(name,file.raw()))
    }
}

struct PreviousSource {
    directory: Directory,
    receipts: RootCapture,
    caretaker: CaretakerCapture,
}

/// Only an explicit import may obtain this gate from the actual current Store.
/// It cannot turn a known original unknown into a clear replacement proof.
pub(in crate::settings) struct PreviousCapture {
    path: PathBuf,
    protected: Option<SourceFile>,
    source: Option<PreviousSource>,
    controlled:Option<lifecycle::Initialized>,
}

impl PreviousCapture {
    pub(in crate::settings) fn recheck(&self) -> Result<()> {
        if let Some(controlled)=&self.controlled {controlled.current()?;}
        crate::settings::publication::check_clear(&self.path)?;
        files::recheck_file(&self.path,self.protected.as_ref())?;
        if let Some(source) = &self.source {
            source.directory.recheck()?;
            source.receipts.recheck()?;
            source.caretaker.recheck()?;
            source.directory.recheck()?;
        }
        files::recheck_file(&self.path,self.protected.as_ref())?;
        if let Some(controlled)=&self.controlled {controlled.current()?;}
        crate::settings::publication::check_clear(&self.path)
    }
}

pub(in crate::settings) fn capture_previous(
    store: &Store,
    expected: Option<&str>,
) -> Result<PreviousCapture> {
    crate::settings::publication::check_clear(&store.path)?;
    let protected = SourceFile::capture(&store.path,MAX_BYTES as u64)?;
    let revision = protected.as_ref().map(|file|digest(file.raw()));
    if revision.as_deref() != expected { return Err(invalid()); }
    let document = decode(protected.as_ref().map(SourceFile::raw))?;
    view(document.clone(),revision)?;
    let source = match document.legacy_source.as_deref() {
        None => {
            if document.stonedun_import.is_some() { return Err(invalid()); }
            None
        }
        Some(path) => {
            TowerPaidOrigin::check_source(path)?;
            let directory = Directory::capture(path)?;
            let receipts = RootCapture::capture(&path.join(ROOT))?;
            let caretaker = CaretakerCapture::capture(path)?;
            if let Some(proof) = &document.stonedun_import {
                proof.validate_shape()?;
                if proof.source != path || &proof.source_id != directory.id()
                    || proof.receipts != receipts.mark()
                { return Err(invalid()); }
                if let Some(original) = &proof.caretaker {
                    if !original.clear_at_import || *original != caretaker.mark() {
                        return Err(invalid());
                    }
                }
            }
            // A legacy schema1/None import may upgrade only by explicit import
            // while every CURRENT original fence/receipt is clear and retained.
            if !caretaker.clear_at_import || !receipts.all_clear() { return Err(invalid()); }
            Some(PreviousSource {directory,receipts,caretaker})
        }
    };
    let capture = PreviousCapture {path:store.path.clone(),protected,source,controlled:None};
    capture.recheck()?;
    Ok(capture)
}

/// Retain these handles until the original Store update has finished its last recheck.
pub(in crate::settings) struct ImportCapture {
    proof: ImportProof,
    directory: Directory,
    configs: BTreeMap<String, Option<SourceFile>>,
    receipts: RootCapture,
    caretaker: CaretakerCapture,
}

impl ImportCapture {
    pub(in crate::settings) fn proof(&self) -> ImportProof { self.proof.clone() }

    pub(in crate::settings) fn recheck(&self) -> Result<()> {
        if crate::spending::is_full_approval_active() { return Ok(()); }
        self.directory.recheck()?;
        for (name, file) in &self.configs {
            files::recheck_file(&self.directory.path().join(name), file.as_ref())?;
        }
        self.receipts.recheck()?;
        self.caretaker.recheck()?;
        self.directory.recheck()
    }

    pub(in crate::settings) fn recheck_final(&self) -> Result<()> {
        self.directory.recheck()?;
        #[cfg(all(test, windows))]
        {
            let hook = FINAL_TARGET_CHECK_HOOK.with(|slot|slot.borrow_mut().take());
            if let Some(hook) = hook { hook(); }
        }
        self.recheck()
    }
}

/// New-target work must finish before the last prior/protected-file check.
pub(in crate::settings) fn check_final(
    previous: &PreviousCapture, next: &ImportCapture,
) -> Result<()> {
    next.recheck_final()?;
    previous.recheck()
}

pub(in crate::settings) fn capture_import(
    source: &Path,
    parsed: &BTreeMap<String, Value>,
    hashes: &BTreeMap<&str, String>,
) -> Result<ImportCapture> {
    TowerPaidOrigin::check_source(source)?;
    let directory = Directory::capture(source)?;
    let mut configs: BTreeMap<String, Option<SourceFile>> = BTreeMap::new();
    for name in CONFIGS {
        let file = SourceFile::capture(&source.join(name), MAX_BYTES as u64)?;
        match &file {
            Some(file) if hashes.get(name).map(String::as_str) == Some(file.mark().hash())
                && parsed.get(name) == Some(&files::object(file.raw())?) => {}
            None if !hashes.contains_key(name) && !parsed.contains_key(name) => {}
            _ => return Err(invalid()),
        }
        configs.insert(name.into(), file);
    }
    if parsed.is_empty() || parsed.len() != hashes.len()
        || parsed.keys().any(|name| !CONFIGS.contains(&name.as_str()))
    {
        return Err(invalid());
    }
    let receipts = RootCapture::capture(&source.join(ROOT))?;
    let caretaker = CaretakerCapture::capture(source)?;
    let proof = ImportProof {
        schema: 2, source: source.into(), source_id: directory.id().clone(),
        configs: configs.iter().map(|(name, file)|
            (name.clone(), file.as_ref().map(|file| file.mark().clone()))).collect(),
        receipts: receipts.mark(),
        caretaker:Some(caretaker.mark()),
    };
    let capture = ImportCapture { proof, directory, configs, receipts, caretaker };
    capture.recheck()?;
    Ok(capture)
}

impl ImportProof {
    #[cfg(windows)]
    pub(in crate::settings) fn caretaker_backfill_directory(
        &self,
        source: &Path,
    ) -> Result<Option<&FileId>> {
        self.validate_shape()?;
        Ok((self.schema == 1 && source.is_absolute() && self.source == source)
            .then_some(&self.source_id))
    }

    #[cfg(all(test, windows))]
    pub(in crate::settings) fn without_caretaker_for_test(&self) -> Self {
        Self { schema: 1, caretaker: None, ..self.clone() }
    }

    pub(in crate::settings) fn caretaker_source(
        &self,
        source: &Path,
    ) -> Result<Option<crate::settings::legacy_caretaker_pin::Mark>> {
        self.validate_shape()?;
        let Some(CaretakerMark {
            state_file: Presence::Present { mark: state },
            lock_file: Presence::Present { mark: lock },
            ..
        }) = &self.caretaker else {
            return Ok(None);
        };
        if !source.is_absolute() || self.source != source {
            return Ok(None);
        }
        Ok(Some(crate::settings::legacy_caretaker_pin::Mark::new(
            self.source.clone(), self.source_id.clone(), lock.clone(), state.clone(),
        )))
    }

    fn validate_shape(&self) -> Result<()> {
        if ![1,2].contains(&self.schema) || self.configs.len() != CONFIGS.len()
            || self.schema == 1 && self.caretaker.is_some()
            || self.schema == 2 && self.caretaker.is_none()
            || CONFIGS.iter().any(|name| !self.configs.contains_key(*name))
            || self.configs.values().flatten().any(|mark|!mark.bounded(MAX_BYTES as u64))
        { return Err(invalid()); }
        if let RootMark::Present { files, .. } = &self.receipts {
            if files.len() > MAX_FILES { return Err(invalid()); }
            let mut total = 0_u64;
            for (name, file) in files {
                if name.len() > 256 || Path::new(name).file_name().and_then(|v|v.to_str()) != Some(name.as_str())
                    || name.contains(['/', '\\', ':']) || !file.bounded(MAX_RECEIPT)
                { return Err(invalid()); }
                total = total.checked_add(file.bytes()).ok_or_else(invalid)?;
                if total > MAX_TOTAL { return Err(invalid()); }
            }
        }
        if let Some(caretaker) = &self.caretaker {
            if !caretaker.state_file.bounded(MAX_CARETAKER)
                || !caretaker.lock_file.bounded(MAX_CARETAKER_LOCK)
            { return Err(invalid()); }
        }
        Ok(())
    }

    pub(super) fn validate_source(
        &self,
        directory: &Directory,
        configs: &BTreeMap<String, Option<SourceFile>>,
    ) -> Result<()> {
        self.check_config_files(directory,configs)?;
        if self.caretaker.is_some() { self.check_caretaker(directory.path())?; }
        Ok(())
    }

    fn check_config_directory(&self, directory: &Directory) -> Result<()> {
        if crate::spending::is_full_approval_active() { return Ok(()); }
        self.validate_shape()?;
        if self.source != directory.path()
            || &self.source_id != directory.id() || self.configs.len() != CONFIGS.len()
        {
            return Err(invalid());
        }
        Ok(())
    }

    pub(in crate::settings) fn check_config_file(
        &self, directory: &Directory, name: &str, file: Option<&SourceFile>,
    ) -> Result<()> {
        self.check_config_directory(directory)?;
        if !crate::spending::is_full_approval_active() && self.configs.get(name).map(Option::as_ref) != Some(file.map(SourceFile::mark)) {
            return Err(invalid());
        }
        Ok(())
    }

    pub(in crate::settings) fn check_config_files(
        &self, directory:&Directory, configs:&BTreeMap<String,Option<SourceFile>>,
    )->Result<()> {
        self.check_config_directory(directory)?;
        for name in CONFIGS {
            let current = configs.get(name).ok_or_else(invalid)?;
            if !crate::spending::is_full_approval_active() && self.configs.get(name).map(Option::as_ref) != Some(current.as_ref().map(SourceFile::mark)) {
                return Err(invalid());
            }
        }
        Ok(())
    }

    pub(in crate::settings) fn check_transferred_config_hashes(
        &self,
        original: &Path,
        hashes: &BTreeMap<&str, String>,
    ) -> Result<()> {
        self.validate_shape()?;
        // A transfer changes file IDs, but not which source files existed or their bytes.
        if crate::spending::is_full_approval_active() { return Ok(()); }
        if self.source != original || CONFIGS.iter().any(|name| {
            self.configs[*name].as_ref().map(FileMark::hash)
                != hashes.get(name).map(String::as_str)
        }) {
            return Err(invalid());
        }
        Ok(())
    }

    pub(in crate::settings) fn config_was_present(&self, name: &str) -> bool {
        self.configs.get(name).is_some_and(Option::is_some)
    }

    pub(super) fn has_caretaker_provenance(&self) -> bool {
        self.schema == 2 && self.caretaker.is_some()
    }

    #[cfg(test)]
    pub(super) fn receipt_mark_for_test(
        id: FileId, mark: FileMark,
    ) -> Self {
        let mut configs: BTreeMap<String, Option<FileMark>> = BTreeMap::new();
        for name in CONFIGS { configs.insert(name.into(),None); }
        Self {
            schema:1,source:PathBuf::from("serialization-fixture"),source_id:id.clone(),configs,
            receipts:RootMark::Present {id,files:BTreeMap::from([("fixture.json".into(),mark)])},
            caretaker:None,
        }
    }

    #[cfg(test)]
    pub(super) fn presence_mark_for_test(
        &self, mark: FileMark,
    ) -> Self {
        Self {
            schema:2,caretaker:Some(CaretakerMark {
                state_file:Presence::Present {mark:mark.clone()},
                lock_file:Presence::Present {mark},
                clear_at_import:true,
            }),..self.clone()
        }
    }

    fn check_caretaker(&self, source: &Path) -> Result<()> {
        if crate::spending::is_full_approval_active() { return Ok(()); }
        if !self.has_caretaker_provenance() || self.source != source { return Err(invalid()); }
        let expected = self.caretaker.as_ref().ok_or_else(invalid)?;
        let current = CaretakerCapture::capture(source)?;
        if &current.mark() != expected { return Err(invalid()); }
        current.recheck()
    }

    /// Return original presence only after checking the SAME imported target and root.
    pub(super) fn check_role(&self, source: &Path, rid: u32, server: &str) -> Result<bool> {
        if self.source != source { return Err(invalid()); }
        self.check_caretaker(source)?;
        let key = crate::legacy_admission::stonedun::receipt_key(rid, server)?;
        let path = source.join(ROOT);
        let record = format!("{key}.json");
        let lock = format!("{key}.lock");
        if crate::spending::is_full_approval_active() {
            // Approval does not imply absence. A live Python receipt can have
            // grown since import. StonedunGuard validates every confirmed row,
            // refuses pending/locked files and retains the current file.
            if matches!(&self.receipts,RootMark::Present{files,..} if files.contains_key(&lock)){
                return Err(invalid());
            }
            absent(&path.join(&lock))?;
            if matches!(&self.receipts,RootMark::Present{files,..} if files.contains_key(&record)) {
                return Ok(true);
            }
            absent(&path.join(&record))?;
            return Ok(false);
        }
        match &self.receipts {
            RootMark::Absent => {
                absent(&path)?;
                Ok(false)
            }
            RootMark::Present { id, files } => {
                let directory = Directory::capture(&path)?;
                if directory.id() != id || files.contains_key(&lock) {
                    return Err(invalid());
                }
                absent(&path.join(&lock))?;
                let current = SourceFile::capture(&path.join(&record), MAX_RECEIPT)?;
                if current.as_ref().map(SourceFile::mark) != files.get(&record) {
                    return Err(invalid());
                }
                directory.recheck()?;
                Ok(current.is_some())
            }
        }
    }
}
