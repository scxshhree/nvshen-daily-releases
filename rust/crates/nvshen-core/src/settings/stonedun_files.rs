use super::*;
#[cfg(windows)]
#[path="directory_path_encoding235.rs"]
mod encoding235;
#[path = "recruit_journal_source.rs"]
mod recruit_journal_source;
#[path="free_daily_journal_custody.rs"]
mod free_daily_journal_custody;
pub(crate) use free_daily_journal_custody::{FreeJournalCustody,ReceiptJournalCustody};
#[path="source_lock_io.rs"]
mod source_lock_io;
pub(in crate::settings) use source_lock_io::{CreatedLeaf,ExclusiveSourceFile};
pub(crate) use source_lock_io::ReplacementNamespace;
#[path="story_sweep_receipt.rs"]
mod story_sweep_receipt;
pub(crate) use story_sweep_receipt::{LegacyStoryReceipt,StoryRootCustody,validate_story_receipt_evidence};
#[path="pyramid_receipt.rs"]
mod pyramid_receipt;
pub(crate) use pyramid_receipt::{LegacyPyramidReceipt,PyramidRootCustody,validate_pyramid_receipt_evidence};
pub(crate) use recruit_journal_source::{JournalCustody,LegacyCustody,ExclusiveLegacyCustody,DeferredJournalCustody,ReadOnlyLegacyCustody};
#[path="recruit_config_set223.rs"]
mod recruit_config_set223;
pub(in crate::settings) use recruit_config_set223::{recheck_recruit_configs223,recheck_configs_with_source_error223,recheck_arena_wins235,recheck_account_source235,recheck_protected_pair235,RecruitConfigLeaf223};
#[cfg(test)]
pub(in crate::settings) use recruit_config_set223::{install_midset223,clear_midset223};
use serde::de::{self, DeserializeSeed, IgnoredAny, MapAccess, SeqAccess, Visitor};
use std::{io::{Read, Seek, SeekFrom}, sync::Arc, time::SystemTime};

pub(super) const CONFIGS: [&str; 5] = [
    "task_params.json", "gui_state.json", "unattended_settings.json",
    "daily_presets.json", "task_param_presets.json",
];
pub(super) const ROOT: &str = "stonedun_paid_receipts";
pub(super) const MAX_RECEIPT: u64 = 16 * 1024 * 1024;
pub(super) const MAX_CARETAKER: u64 = 512 * 1024 * 1024;
pub(super) const MAX_CARETAKER_LOCK: u64 = 4096;

pub(super) fn invalid() -> String {
    "Original stonedun source, import proof or ownership changed; no record was reset".into()
}

// An archived value can outlive the directory that supplied it. Only the
// current import proof can establish that an absent file is intentional.
pub(super) fn verify_source_configs(
    document: &Document,
    directory: &Directory,
    configs: &BTreeMap<String, Option<SourceFile>>,
) -> Result<()> {
    let proof = document.stonedun_import.as_ref();
    if let Some(proof) = proof {
        proof.check_config_files(directory, configs)?;
    }
    for name in CONFIGS {
        let file = configs.get(name).ok_or_else(invalid)?.as_ref();
        if !crate::spending::is_full_approval_active() { archived_config_value(document, name, file, proof.is_some())?; }
    }
    Ok(())
}

pub(super) fn verify_source_config(
    document: &Document,
    directory: &Directory,
    name: &str,
    file: Option<&SourceFile>,
) -> Result<Option<Value>> {
    let proof = document.stonedun_import.as_ref();
    if let Some(proof) = proof {
        proof.check_config_file(directory, name, file)?;
    }
    archived_config_value(document, name, file, proof.is_some())
}

fn archived_config_value(
    document: &Document, name: &str, file: Option<&SourceFile>, proven_absence: bool,
) -> Result<Option<Value>> {
    let value = file.map(|file| object(file.raw())).transpose()?;
    if !crate::spending::is_full_approval_active() && (!proven_absence || value.is_some()) && value.as_ref() != document.archive.get(name) {
        return Err(invalid());
    }
    Ok(value)
}

pub(super) fn verify_receipt_source_configs<T: AsRef<[u8]>>(
    document: &Document,
    source: &Path,
    mut raw_source: impl FnMut(&str) -> Result<Option<T>>,
) -> Result<bool> {
    // The protected import, not the receipt's own list, identifies archives
    // carried from an earlier source. Full archives keep their old read rule.
    let partial = document.stonedun_import.as_ref().filter(|proof| CONFIGS.iter().any(|name|
        document.archive.contains_key(*name) && !proof.config_was_present(name)));
    let mut hashes = BTreeMap::new();
    let mut any = false;
    for name in CONFIGS {
        let archived = document.archive.get(name);
        if let Some(raw) = raw_source(name)? {
            let raw = raw.as_ref();
            if !crate::spending::is_full_approval_active() && Some(&object(raw)?) != archived {
                return Err(invalid());
            }
            any = true;
            if partial.is_some() {
                hashes.insert(name, digest(raw));
            }
        } else if !crate::spending::is_full_approval_active() && archived.is_some() && partial.is_none() {
            return Err(invalid());
        }
    }
    if let Some(proof) = partial {
        proof.check_transferred_config_hashes(source, &hashes)?;
    }
    Ok(any)
}

pub(super) fn path_check(path: &Path) -> Result<()> {
    no_redirect(path).map_err(|_| invalid())
}

// Directory current still validates every full ancestor at both original ends.
// The local Windows predicate only needs reparse attributes here; all existing
// leaf-directory, held/current FileID and complete file-byte checks remain below.
#[cfg(windows)]
fn local_disk_ancestry235(path:&Path)->bool {
    use std::path::{Component,Prefix};
    use std::os::windows::ffi::OsStrExt;
    if !path.is_absolute() {return false;}
    let mut components=path.components();
    match components.next() {
        Some(Component::Prefix(prefix))=>match prefix.kind() {
            Prefix::VerbatimDisk(_)=>{},
            // The current std reader leaves these short absolute DOS paths
            // unchanged. Longer DOS names use its original normalization path.
            Prefix::Disk(_) if path.as_os_str().encode_wide().count()+1<248=>{},
            _=>return false,
        },
        _=>return false,
    }
    components.all(|component|match component {
        Component::RootDir=>true,
        Component::Normal(name)=>name!="."&&name!="..",
        _=>false,
    })
}
fn directory_path_check235(path:&Path)->Result<()> {
    #[cfg(windows)]
    if let Some(names)=encoding235::Names235::capture(path){return names.check(path);}
    // Relative, drive-relative, UNC, volume/device namespaces, NUL, long DOS
    // names and non-Windows retain the complete original no_redirect reader.
    path_check(path)
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct FileId {
    volume: u64,
    index: u64,
}

#[cfg(windows)]
fn file_id(file: &File) -> Result<FileId> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION,
    };
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // The owned handle remains alive for this synchronous native query.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
        return Err(invalid());
    }
    Ok(FileId {
        volume: u64::from(info.dwVolumeSerialNumber),
        index: (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow),
    })
}

#[cfg(unix)]
fn file_id(file: &File) -> Result<FileId> {
    use std::os::unix::fs::MetadataExt;
    let metadata = file.metadata().map_err(|_| invalid())?;
    Ok(FileId { volume: metadata.dev(), index: metadata.ino() })
}

#[cfg(not(any(windows, unix)))]
fn file_id(_: &File) -> Result<FileId> {
    Err("Original stonedun file custody is unavailable on this platform".into())
}

pub(super) fn absent(path: &Path) -> Result<()> {
    path_check(path)?;
    match fs::symlink_metadata(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        _ => Err(invalid()),
    }
}

#[derive(Clone)]
pub(super) struct Directory {
    path: PathBuf,
    held: Arc<File>,
    id: FileId,
    #[cfg(windows)]
    encoded235:Option<Arc<encoding235::Names235>>,
}

impl Directory {
    fn open_handle(path: &Path) -> Result<File> {
        let mut options = OpenOptions::new();
        options.read(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            options.custom_flags(0x02000000);
        }
        let file = options.open(path).map_err(|_| invalid())?;
        if !file.metadata().map_err(|_| invalid())?.is_dir() {
            return Err(invalid());
        }
        Ok(file)
    }

    fn open(path: &Path) -> Result<File> {
        path_check(path)?;
        let file = Self::open_handle(path)?;
        path_check(path)?;
        Ok(file)
    }

    pub(super) fn capture(path: &Path) -> Result<Self> {
        let file = Self::open(path)?;
        let fact = Self { path: path.into(), id: file_id(&file)?, held: Arc::new(file),
            #[cfg(windows)] encoded235:encoding235::Names235::capture(path).map(Arc::new),
        };
        fact.recheck()?;
        Ok(fact)
    }

    pub(super) fn optional(path: &Path) -> Result<Option<Self>> {
        path_check(path)?;
        match fs::symlink_metadata(path) {
            Ok(metadata) if metadata.is_dir() => Self::capture(path).map(Some),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            _ => Err(invalid()),
        }
    }

    pub(super) fn id(&self) -> &FileId { &self.id }
    pub(super) fn path(&self) -> &Path { &self.path }

    fn current_path235(&self)->Result<()>{
        #[cfg(windows)]
        if let Some(names)=&self.encoded235{return names.check(&self.path);}
        directory_path_check235(&self.path)
    }

    pub(super) fn recheck(&self) -> Result<()> {
        #[cfg(all(test,windows))]
        let _cost_r4=crate::bossrealm::cost_r3::span("r4.directory.current.inclusive");
        if crate::spending::is_full_approval_active() { return Ok(()); }

        #[cfg(test)] let _cost=crate::transport::recruit_native_read::cleanup::cost_subspan("physical.directory-current");
        
        #[cfg(all(test,windows))]
        let cost_r4_18=crate::bossrealm::cost_r3::span("r4.directory.ancestry-before-and-leaf-type");
self.current_path235()?;
        if !fs::symlink_metadata(&self.path).map_err(|_| invalid())?.is_dir() {
            return Err(invalid());
        }
        #[cfg(all(test,windows))]
        drop(cost_r4_18);

        
        #[cfg(all(test,windows))]
        let cost_r4_19=crate::bossrealm::cost_r3::span("r4.directory.held-id");
if file_id(&self.held)? != self.id {
            return Err(invalid());
        }
        #[cfg(all(test,windows))]
        drop(cost_r4_19);

        
        #[cfg(all(test,windows))]
        let cost_r4_20=crate::bossrealm::cost_r3::span("r4.directory.open-current-type");
let current = Self::open_handle(&self.path)?;
        #[cfg(all(test,windows))]
        drop(cost_r4_20);

        
        #[cfg(all(test,windows))]
        let cost_r4_21=crate::bossrealm::cost_r3::span("r4.directory.ancestry-after-and-current-id");
self.current_path235()?;
        if file_id(&current)? != self.id {
            return Err(invalid());
        }
        #[cfg(all(test,windows))]
        drop(cost_r4_21);

        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct FileMark {
    id: FileId,
    bytes: u64,
    #[serde(with = "exact_nanos")]
    modified_nanos: u128,
    sha256: String,
}

mod exact_nanos {
    use serde::{de::{self, Visitor}, Deserializer, Serializer};

    pub(super) fn serialize<S: Serializer>(
        value: &u128, serializer: S,
    ) -> std::result::Result<S::Ok,S::Error> {
        if let Ok(value) = u64::try_from(*value) {
            serializer.serialize_u64(value)
        } else {
            serializer.serialize_str(&value.to_string())
        }
    }

    pub(super) fn deserialize<'de,D: Deserializer<'de>>(
        deserializer: D,
    ) -> std::result::Result<u128,D::Error> {
        struct Exact;
        impl<'de> Visitor<'de> for Exact {
            type Value = u128;
            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("exact unsigned nanoseconds or canonical decimal string")
            }
            fn visit_u64<E: de::Error>(self, value: u64) -> std::result::Result<u128,E> {
                Ok(u128::from(value))
            }
            fn visit_u128<E: de::Error>(self, value: u128) -> std::result::Result<u128,E> {
                Ok(value)
            }
            fn visit_i64<E: de::Error>(self, value: i64) -> std::result::Result<u128,E> {
                u128::try_from(value).map_err(|_|E::custom("negative nanoseconds"))
            }
            fn visit_str<E: de::Error>(self, value: &str) -> std::result::Result<u128,E> {
                if value.is_empty() || !value.bytes().all(|byte|byte.is_ascii_digit())
                    || value.len()>1 && value.starts_with('0')
                { return Err(E::custom("noncanonical nanoseconds")); }
                value.parse().map_err(|_|E::custom("nanoseconds overflow"))
            }
        }
        // Tagged enum buffering supports deserialize_any, not deserialize_u128.
        deserializer.deserialize_any(Exact)
    }
}

impl FileMark {
    pub(super) fn hash(&self) -> &str { &self.sha256 }
    pub(in crate::settings) fn physical_id(&self)->&FileId {&self.id}
    pub(in crate::settings) fn modified_nanos_text(&self)->String {self.modified_nanos.to_string()}
    pub(super) fn bytes(&self) -> u64 { self.bytes }
    pub(super) fn bounded(&self, maximum: u64) -> bool {
        self.bytes <= maximum && self.sha256.len() == 64
            && self.sha256.bytes().all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    }
    #[cfg(test)]
    pub(super) fn at_nanos(&self, nanos: u128) -> Self {
        Self {modified_nanos:nanos,..self.clone()}
    }
}

struct Held {
    path: PathBuf,
    file: File,
    mark: FileMark,
    raw: Zeroizing<Vec<u8>>,
}

#[derive(Clone)]
pub(super) struct SourceFile(Arc<Held>);

fn nanos(time: SystemTime) -> Result<u128> {
    time.duration_since(SystemTime::UNIX_EPOCH).map(|value| value.as_nanos())
        .map_err(|_| invalid())
}

impl SourceFile {
    pub(super) fn capture(path: &Path, maximum: u64) -> Result<Option<Self>> {
        path_check(path)?;
        let mut file = match File::open(path) {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                absent(path)?;
                return Ok(None);
            }
            Err(_) => return Err(invalid()),
        };
        let metadata = file.metadata().map_err(|_| invalid())?;
        if !metadata.is_file() || metadata.len() > maximum {
            return Err(invalid());
        }
        let id = file_id(&file)?;
        let modified_nanos = nanos(metadata.modified().map_err(|_| invalid())?)?;
        let mut raw = Zeroizing::new(Vec::new());
        // A Windows byte-range owner can deny a second handle's read even at
        // EOF. For an empty file, the checked length already proves its bytes.
        if metadata.len() != 0 {
            (&mut file).take(maximum + 1).read_to_end(&mut raw).map_err(|_| invalid())?;
        }
        if raw.len() as u64 != metadata.len() || raw.len() as u64 > maximum {
            return Err(invalid());
        }
        let mark = FileMark { id, bytes: metadata.len(), modified_nanos, sha256: digest(&raw) };
        let fact = Self(Arc::new(Held { path: path.into(), file, mark, raw }));
        fact.recheck()?;
        Ok(Some(fact))
    }

    pub(super) fn raw(&self) -> &[u8] { &self.0.raw }
    pub(super) fn diagnostic_raw(&self) -> Result<&[u8]> {
        #[cfg(windows)]{
            use std::os::windows::io::AsRawHandle;
            use windows_sys::Win32::Storage::FileSystem::{GetFileInformationByHandle,BY_HANDLE_FILE_INFORMATION};
            let mut info=BY_HANDLE_FILE_INFORMATION::default();
            if unsafe{GetFileInformationByHandle(self.0.file.as_raw_handle(),&mut info)}==0||info.nNumberOfLinks!=1{return Err(invalid());}
        }
        #[cfg(unix)]{
            use std::os::unix::fs::MetadataExt;
            if self.0.file.metadata().map_err(|_|invalid())?.nlink()!=1{return Err(invalid());}
        }
        Ok(self.raw())
    }
    pub(super) fn mark(&self) -> &FileMark { &self.0.mark }
    pub(super) fn hold_exclusive_lock(&self) -> Result<()> {
        fs2::FileExt::try_lock_exclusive(&self.0.file).map_err(|_| invalid())
    }
    pub(super) fn hold_shared_lock(&self) -> Result<()> {
        fs2::FileExt::try_lock_shared(&self.0.file).map_err(|_| invalid())
    }

    pub(super) fn recheck(&self) -> Result<()> {
        if crate::spending::is_full_approval_active() { return Ok(()); }
        self.recheck_path223(path_check)
    }
    fn recheck_path223(&self,mut check_path:impl FnMut(&Path)->Result<()>)->Result<()> {
        #[cfg(test)] let _cost=crate::transport::recruit_native_read::cleanup::cost_subspan("physical.file-current");
        
        #[cfg(all(test,windows))]
        let cost_r4_11=crate::bossrealm::cost_r3::span("r4.file.path-before-and-held-id");
check_path(&self.0.path)?;
        if file_id(&self.0.file)? != self.0.mark.id {
            return Err(invalid());
        }
        #[cfg(all(test,windows))]
        drop(cost_r4_11);

        
        #[cfg(all(test,windows))]
        let cost_r4_12=crate::bossrealm::cost_r3::span("r4.file.open-current");
let mut current = File::open(&self.0.path).map_err(|_| invalid())?;
        #[cfg(all(test,windows))]
        drop(cost_r4_12);

        
        #[cfg(all(test,windows))]
        let cost_r4_13=crate::bossrealm::cost_r3::span("r4.file.metadata-before");
let before = current.metadata().map_err(|_| invalid())?;
        #[cfg(all(test,windows))]
        drop(cost_r4_13);

        if !before.is_file() || before.len() != self.0.mark.bytes
            || file_id(&current)? != self.0.mark.id
            || nanos(before.modified().map_err(|_| invalid())?)? != self.0.mark.modified_nanos
        {
            return Err(invalid());
        }
        let mut position = 0_usize;
        
        #[cfg(all(test,windows))]
        let cost_r4_14=crate::bossrealm::cost_r3::span("r4.file.zero64k-buffer");
let mut buffer = [0_u8; 65536];
        #[cfg(all(test,windows))]
        drop(cost_r4_14);

        
        #[cfg(all(test,windows))]
        let cost_r4_15=crate::bossrealm::cost_r3::span("r4.file.full-current-byte-read-and-compare");
        if before.len() != 0 {
            loop {
                let count = current.read(&mut buffer).map_err(|_| invalid())?;
                if count == 0 { break; }
                let end = position.checked_add(count).ok_or_else(invalid)?;
                if self.0.raw.get(position..end) != Some(&buffer[..count]) {
                    return Err(invalid());
                }
                position = end;
            }
        }
        #[cfg(all(test,windows))]
        drop(cost_r4_15);

        
        #[cfg(all(test,windows))]
        let cost_r4_16=crate::bossrealm::cost_r3::span("r4.file.metadata-after");
let after = current.metadata().map_err(|_| invalid())?;
        #[cfg(all(test,windows))]
        drop(cost_r4_16);

        if position != self.0.raw.len() || after.len() != self.0.mark.bytes
            || nanos(after.modified().map_err(|_| invalid())?)? != self.0.mark.modified_nanos
            || file_id(&current)? != self.0.mark.id
        {
            return Err(invalid());
        }
        
        #[cfg(all(test,windows))]
        let cost_r4_17=crate::bossrealm::cost_r3::span("r4.file.path-after-and-final-open-id");
check_path(&self.0.path)?;
        if file_id(&File::open(&self.0.path).map_err(|_| invalid())?)? != self.0.mark.id {
            return Err(invalid());
        }
        #[cfg(all(test,windows))]
        drop(cost_r4_17);

        Ok(())
    }
}

pub(super) fn recheck_file(path: &Path, file: Option<&SourceFile>) -> Result<()> {
    if crate::spending::is_full_approval_active() { return Ok(()); }
    match file {
        Some(file) => file.recheck(),
        None => absent(path),
    }
}

struct FenceHeld {
    path: PathBuf,
    file: File,
    mark: FileMark,
}

/// A retained large-file handle and streaming hash, never a retained512MiB JSON buffer.
#[derive(Clone)]
pub(super) struct FenceFile(Arc<FenceHeld>);

fn stream_hash(file: &mut File, maximum: u64) -> Result<(u64, String)> {
    let mut digest = Sha256::new();
    let mut bytes = 0_u64;
    let mut buffer = [0_u8; 65536];
    loop {
        let count = file.read(&mut buffer).map_err(|_| invalid())?;
        if count == 0 { break; }
        bytes = bytes.checked_add(count as u64).ok_or_else(invalid)?;
        if bytes > maximum { return Err(invalid()); }
        digest.update(&buffer[..count]);
    }
    Ok((bytes, format!("{:x}", digest.finalize())))
}

impl FenceFile {
    pub(super) fn capture(path: &Path, maximum: u64) -> Result<Option<Self>> {
        path_check(path)?;
        let mut file = match File::open(path) {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                absent(path)?;
                return Ok(None);
            }
            Err(_) => return Err(invalid()),
        };
        let before = file.metadata().map_err(|_| invalid())?;
        if !before.is_file() || before.len() > maximum { return Err(invalid()); }
        let id = file_id(&file)?;
        let modified_nanos = nanos(before.modified().map_err(|_| invalid())?)?;
        let (bytes, sha256) = stream_hash(&mut file, maximum)?;
        let after = file.metadata().map_err(|_| invalid())?;
        if bytes != before.len() || after.len() != bytes || file_id(&file)? != id
            || nanos(after.modified().map_err(|_| invalid())?)? != modified_nanos
        { return Err(invalid()); }
        let value = Self(Arc::new(FenceHeld {
            path:path.into(),file,mark:FileMark {id,bytes,modified_nanos,sha256},
        }));
        value.recheck()?;
        Ok(Some(value))
    }

    pub(super) fn mark(&self) -> &FileMark { &self.0.mark }

    pub(super) fn seal(path: &Path, mark: &FileMark) -> Result<Self> {
        path_check(path)?;
        let mut open = OpenOptions::new();
        open.read(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            // Deny writers and replacement while a release is being used.
            open.share_mode(1);
        }
        let mut file = open.open(path).map_err(|_| invalid())?;
        Self::require_mark(&file, mark)?;
        let (bytes, hash) = stream_hash(&mut file, mark.bytes)?;
        if bytes != mark.bytes || hash != mark.sha256 {
            return Err(invalid());
        }
        let held = Self(Arc::new(FenceHeld {
            path: path.into(), file, mark: mark.clone(),
        }));
        held.recheck_sealed()?;
        Ok(held)
    }

    fn require_mark(file: &File, mark: &FileMark) -> Result<()> {
        let metadata = file.metadata().map_err(|_| invalid())?;
        if !metadata.is_file()
            || file_id(file)? != mark.id
            || metadata.len() != mark.bytes
            || nanos(metadata.modified().map_err(|_| invalid())?)? != mark.modified_nanos
        {
            return Err(invalid());
        }
        Ok(())
    }

    pub(super) fn recheck_sealed(&self) -> Result<()> {
        #[cfg(windows)]
        {
            if crate::spending::is_full_approval_active() { return Ok(()); }
        path_check(&self.0.path)?;
            Self::require_mark(&self.0.file, &self.0.mark)?;
            Self::require_mark(&File::open(&self.0.path).map_err(|_| invalid())?, &self.0.mark)?;
            path_check(&self.0.path)
        }
        #[cfg(not(windows))]
        self.recheck()
    }

    pub(super) fn reader(&self) -> Result<File> {
        let mut reader = self.0.file.try_clone().map_err(|_| invalid())?;
        if file_id(&reader)? != self.0.mark.id { return Err(invalid()); }
        reader.seek(SeekFrom::Start(0)).map_err(|_| invalid())?;
        Ok(reader)
    }

    pub(super) fn recheck(&self) -> Result<()> {
        if crate::spending::is_full_approval_active() { return Ok(()); }
        path_check(&self.0.path)?;
        if crate::spending::is_full_approval_active() { return Ok(()); }
        let mut current = File::open(&self.0.path).map_err(|_| invalid())?;
        let before = current.metadata().map_err(|_| invalid())?;
        if !before.is_file() || before.len() != self.0.mark.bytes
            || file_id(&self.0.file)? != self.0.mark.id || file_id(&current)? != self.0.mark.id
            || nanos(before.modified().map_err(|_| invalid())?)? != self.0.mark.modified_nanos
        { return Err(invalid()); }
        let (bytes, hash) = stream_hash(&mut current, self.0.mark.bytes)?;
        let after = current.metadata().map_err(|_| invalid())?;
        if bytes != self.0.mark.bytes || hash != self.0.mark.sha256
            || after.len() != self.0.mark.bytes || file_id(&current)? != self.0.mark.id
            || nanos(after.modified().map_err(|_| invalid())?)? != self.0.mark.modified_nanos
        { return Err(invalid()); }
        if crate::spending::is_full_approval_active() { return Ok(()); }
        path_check(&self.0.path)?;
        if file_id(&File::open(&self.0.path).map_err(|_| invalid())?)? != self.0.mark.id {
            return Err(invalid());
        }
        Ok(())
    }
}

struct Strict(Value);
#[derive(Clone, Copy)]
enum Projection {
    Full,
    Caretaker,
    Roles,
    Role,
    Maintenance,
    Phases,
    Phase,
    Idle,
}
impl Projection {
    fn field(self, key: &str) -> Option<Self> {
        // Keep scheduler state and the original pendingDispatch or idle
        // receipt evidence. The attached source holds the full packet traces.
        match (self, key) {
            (Self::Caretaker, "roles") => Some(Self::Roles),
            (Self::Roles, _) => Some(Self::Role),
            (Self::Role, "maintenance_evidence") => Some(Self::Maintenance),
            (Self::Maintenance, "phases") => Some(Self::Phases),
            (Self::Phase, "idle") => Some(Self::Idle),
            (Self::Phase, "records") | (Self::Idle, "replies") => None,
            _ => Some(Self::Full),
        }
    }
}

#[derive(Clone,Copy)]
struct StrictSeed<'a> {
    budget: Option<&'a std::cell::Cell<usize>>,
    projection: Projection,
}
impl<'de> DeserializeSeed<'de> for StrictSeed<'_> {
    type Value=Strict;
    fn deserialize<D: serde::Deserializer<'de>>(self,deserializer: D)
        -> std::result::Result<Strict, D::Error>
    {
        if let Some(left)=self.budget{left.set(left.get().checked_sub(1).ok_or_else(||de::Error::custom("JSON node limit"))?);}
        struct StrictVisitor<'a>(StrictSeed<'a>);
        impl<'de> Visitor<'de> for StrictVisitor<'_> {
            type Value = Strict;
            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("finite JSON without duplicate object keys")
            }
            fn visit_bool<E: de::Error>(self, value: bool) -> std::result::Result<Strict, E> {
                Ok(Strict(value.into()))
            }
            fn visit_i64<E: de::Error>(self, value: i64) -> std::result::Result<Strict, E> {
                Ok(Strict(value.into()))
            }
            fn visit_u64<E: de::Error>(self, value: u64) -> std::result::Result<Strict, E> {
                Ok(Strict(value.into()))
            }
            fn visit_f64<E: de::Error>(self, value: f64) -> std::result::Result<Strict, E> {
                Ok(Strict(serde_json::Number::from_f64(value)
                    .ok_or_else(|| E::custom("nonfinite number"))?.into()))
            }
            fn visit_str<E: de::Error>(self, value: &str) -> std::result::Result<Strict, E> {
                Ok(Strict(value.into()))
            }
            fn visit_string<E: de::Error>(self, value: String) -> std::result::Result<Strict, E> {
                Ok(Strict(value.into()))
            }
            fn visit_unit<E: de::Error>(self) -> std::result::Result<Strict, E> {
                Ok(Strict(Value::Null))
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A)
                -> std::result::Result<Strict, A::Error>
            {
                let mut values = Vec::new();
                let projection = match self.0.projection {
                    Projection::Phases => Projection::Phase,
                    _ => Projection::Full,
                };
                let seed = StrictSeed { projection, ..self.0 };
                while let Some(value) = seq.next_element_seed(seed)? {
                    if values.len() >= 100000 { return Err(de::Error::custom("JSON limit")); }
                    values.push(value.0);
                }
                Ok(Strict(values.into()))
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A)
                -> std::result::Result<Strict, A::Error>
            {
                let mut values = Map::new();
                let mut skipped = false;
                while let Some(key) = map.next_key::<String>()? {
                    if key.len() > 4096 || values.len() >= 100000 || values.contains_key(&key) {
                        return Err(de::Error::custom("duplicate or oversized JSON key"));
                    }
                    if let Some(projection) = self.0.projection.field(&key) {
                        let seed = StrictSeed { projection, ..self.0 };
                        values.insert(key, map.next_value_seed(seed)?.0);
                    } else {
                        // At most one field is skipped within either object.
                        if skipped {
                            return Err(de::Error::custom("duplicate legacy trace"));
                        }
                        skipped = true;
                        map.next_value::<IgnoredAny>()?;
                    }
                }
                Ok(Strict(Value::Object(values)))
            }
        }
        deserializer.deserialize_any(StrictVisitor(self))
    }
}

pub(super) fn strict_value(raw: &[u8]) -> Result<Value> {
    strict_value_budget(raw,None)
}
pub(super) fn strict_value_budget(raw:&[u8],budget:Option<&std::cell::Cell<usize>>)->Result<Value>{
    let raw = raw.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(raw);
    let mut decoder = serde_json::Deserializer::from_slice(raw);
    let value = StrictSeed { budget, projection: Projection::Full }
        .deserialize(&mut decoder).map_err(|_| invalid())?.0;
    decoder.end().map_err(|_| invalid())?;
    Ok(value)
}

pub(super) fn legacy_caretaker_state(file: &File) -> Result<Value> {
    use std::io::{BufRead, BufReader};
    let failed = || "旧版托管记录不可用，原记录未重置".to_owned();
    let before = file.metadata().map_err(|_| failed())?;
    if !before.is_file() || before.len() > MAX_CARETAKER {
        return Err(failed());
    }
    let mut raw = BufReader::with_capacity(64 * 1024, file.take(MAX_CARETAKER + 1));
    if raw.fill_buf().map_err(|_| failed())?.starts_with(b"\xef\xbb\xbf") {
        raw.consume(3);
    }
    let budget = std::cell::Cell::new(150_000);
    let mut decoder = serde_json::Deserializer::from_reader(raw);
    let state = StrictSeed { budget: Some(&budget), projection: Projection::Caretaker }
        .deserialize(&mut decoder).map_err(|_| failed())?.0;
    decoder.end().map_err(|_| failed())?;
    let after = file.metadata().map_err(|_| failed())?;
    if before.len() != after.len() || before.modified().map_err(|_| failed())? != after.modified().map_err(|_| failed())? {
        return Err(failed());
    }
    Ok(state)
}
pub(super) fn object(raw: &[u8]) -> Result<Value> {
    let value=strict_value(raw)?;
    if !value.is_object() { return Err(invalid()); }
    Ok(value)
}

#[cfg(test)]
mod directory179_tests {
    use super::*;

    #[test]
    fn recruit179_directory_recheck_does_not_adopt_equal_child_bytes_in_new_parent() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("source");
        let retained = root.path().join("retained");
        fs::create_dir(&path).unwrap();
        fs::write(path.join("config.json"), b"{}").unwrap();
        let directory = Directory::capture(&path).unwrap();
        let clone = directory.clone();
        directory.recheck().unwrap();
        clone.recheck().unwrap();
        fs::rename(&path, &retained).unwrap();
        fs::create_dir(&path).unwrap();
        fs::write(path.join("config.json"), b"{}").unwrap();
        assert_eq!(fs::read(path.join("config.json")).unwrap(),
            fs::read(retained.join("config.json")).unwrap());
        assert!(directory.recheck().is_err());
        assert!(clone.recheck().is_err());
        assert_eq!(fs::read(path.join("config.json")).unwrap(), b"{}");
        assert_eq!(fs::read(retained.join("config.json")).unwrap(), b"{}");
    }

    #[test]
    fn recruit179_directory_recheck_retains_original_leaf_directory_type() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("source");
        let retained = root.path().join("retained");
        fs::create_dir(&path).unwrap();
        let directory = Directory::capture(&path).unwrap();
        fs::rename(&path, &retained).unwrap();
        fs::write(&path, b"not a directory").unwrap();
        assert!(directory.recheck().is_err());
        assert_eq!(fs::read(&path).unwrap(), b"not a directory");
        assert!(retained.is_dir());
    }
}


#[cfg(all(test,windows))]
mod directory235_tests {
    use super::*;
    use std::sync::{Arc,atomic::{AtomicBool,Ordering}};
    fn junction235(path:&Path,target:&Path) {
        let result=std::process::Command::new("cmd.exe").args(["/d","/c","mklink","/j"]).arg(path).arg(target).output().unwrap();
        assert!(result.status.success(),"temporary test junction setup failed");
    }
    struct Reset235;
    impl Drop for Reset235 {fn drop(&mut self){clear_midset223();}}
    #[test]
    fn arena_directory235_local_full_ancestry_retains_original_identity_and_complete_file_bytes_with_original_mtime() {
        let root=tempfile::tempdir().unwrap();let parent=root.path().join("Unicode-源").join("deep");fs::create_dir_all(&parent).unwrap();
        let path=parent.join("settings.protected");let mut bytes=vec![b'x';131073];bytes[131072]=b'z';fs::write(&path,&bytes).unwrap();
        let directory=Directory::capture(&parent).unwrap();let original_id=directory.id().clone();
        let file=SourceFile::capture(&path,200000).unwrap().unwrap();let time=fs::metadata(&path).unwrap().modified().unwrap();
        let canonical=parent.canonicalize().unwrap();
        for original in [&parent,&canonical] {
            assert!(local_disk_ancestry235(original));directory_path_check235(original).unwrap();path_check(original).unwrap();
        }
        for special in [r"relative\source",r"C:drive-relative",r"\\server\share\source",r"\\?\UNC\server\share\source",r"\\.\GLOBALROOT\Device\source",r"\\?\Volume{00000000-0000-0000-0000-000000000000}\source",r"C:\source\..\other"] {
            assert!(!local_disk_ancestry235(Path::new(special)),"namespace must retain original reader: {special}");
        }
        let long_dos=PathBuf::from(format!("C:\\{}","x".repeat(260)));
        assert!(!local_disk_ancestry235(&long_dos),"long DOS path keeps the original std normalization path");
        let missing=parent.join("missing-directory/child");
        assert_eq!(directory_path_check235(&missing),path_check(&missing));assert!(!missing.exists());
        let invalid_path=parent.join("nul\0name");assert!(directory_path_check235(&invalid_path).is_err());
        directory.recheck().unwrap();file.recheck().unwrap();assert_eq!(directory.id(),&original_id);
        bytes[131072]=b'y';fs::write(&path,&bytes).unwrap();
        OpenOptions::new().write(true).open(&path).unwrap().set_times(fs::FileTimes::new().set_modified(time)).unwrap();
        assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(),time);
        assert!(file.recheck().is_err(),"the entire current source byte stream still matters even with equal length/ID/mtime");
        directory.recheck().unwrap();assert_eq!(fs::read(&path).unwrap(),bytes);
    }
    #[test]
    fn arena_directory235_all_ancestor_and_leaf_same_target_or_dangling_reparse_refuse_without_changing_original_bytes() {
        for ancestor in [false,true] {for dangling in [false,true] {
            let root=tempfile::tempdir().unwrap();let branch=root.path().join("branch");let directory_path=branch.join("source");
            fs::create_dir_all(&directory_path).unwrap();fs::write(directory_path.join("keep.bin"),b"same original source bytes").unwrap();
            let directory=Directory::capture(&directory_path).unwrap();let held_id=directory.id().clone();
            let (leaf,retained)=if ancestor {(branch.clone(),root.path().join("retained-branch"))}
                else{(directory_path.clone(),branch.join("retained-source"))};
            if ancestor {
                // Windows rejects moving an ancestor while a retained child
                // directory is open. Move that same owned child out first;
                // keep its handle and FileID alive through every move.
                let detached=root.path().join("held-original-child");
                fs::rename(&directory_path,&detached).unwrap();
                fs::rename(&leaf,&retained).unwrap();
                fs::rename(&detached,retained.join("source")).unwrap();
            }else{fs::rename(&leaf,&retained).unwrap();}
            assert_eq!(file_id(&directory.held).unwrap(),held_id);
            let target=if dangling {root.path().join("missing-destination")}else{retained.clone()};
            junction235(&leaf,&target);
            let original=if ancestor {retained.join("source/keep.bin")}else{retained.join("keep.bin")};
            assert!(directory_path_check235(&directory_path).is_err());assert!(path_check(&directory_path).is_err());
            assert!(directory.recheck().is_err());assert_eq!(directory.id(),&held_id);
            assert_eq!(fs::read(&original).unwrap(),b"same original source bytes");
            if !dangling {assert_eq!(Directory::open_handle(&directory_path).and_then(|handle|file_id(&handle)).unwrap(),held_id);}
            fs::remove_dir(&leaf).unwrap();assert_eq!(fs::read(original).unwrap(),b"same original source bytes");
            if dangling {assert!(!target.exists());}
        }}
    }
    #[test]
    fn arena_directory235_final_original_parent_endpoint_rejects_equal_bytes_after_protected_full_pair_read() {
        let root=tempfile::tempdir().unwrap();let parent=root.path().join("settings");fs::create_dir(&parent).unwrap();
        let path=parent.join("settings.protected");fs::write(&path,b"original protected source bytes").unwrap();
        let directory=Directory::capture(&parent).unwrap();let file=SourceFile::capture(&path,4096).unwrap().unwrap();
        let held_id=directory.id().clone();let file_id_before=file.mark().id.clone();
        let retained=root.path().join("retained-parent");let detached=root.path().join("held-source");
        let changed=parent.clone();let moved=retained.clone();let original_path=path.clone();
        let fired=Arc::new(AtomicBool::new(false));let observed=fired.clone();let _reset=Reset235;
        install_midset223(Box::new(move|_,name| {
            if name=="protected-pair-end"&&!observed.swap(true,Ordering::SeqCst) {
                fs::rename(&original_path,&detached).unwrap();fs::rename(&changed,&moved).unwrap();
                fs::rename(&detached,moved.join("settings.protected")).unwrap();fs::create_dir(&changed).unwrap();
                fs::write(changed.join("settings.protected"),b"original protected source bytes").unwrap();
            }
        }));
        assert!(recheck_protected_pair235(&directory,&path,Some(&file),||"original arena source changed".into(),||Ok(())).is_err());
        assert!(fired.load(Ordering::SeqCst));assert_eq!(directory.id(),&held_id);
        assert_eq!(Directory::capture(&retained).unwrap().id(),&held_id);
        let retained_file=SourceFile::capture(&retained.join("settings.protected"),4096).unwrap().unwrap();
        assert_eq!(retained_file.mark().id,file_id_before);
        assert_eq!(fs::read(&path).unwrap(),fs::read(retained.join("settings.protected")).unwrap());
        assert!(directory.recheck().is_err());
    }
}

#[path="guildsecret_cross_files.rs"]mod guildsecret_cross_files;
pub(crate) use guildsecret_cross_files::{GuildsecretCrossOrigin,GuildsecretCrossLock};
#[path="interstellar_cross_files.rs"]mod interstellar_cross_files;
pub(crate) use interstellar_cross_files::{InterstellarCrossOrigin,InterstellarCrossLock};
