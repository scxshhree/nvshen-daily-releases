//! Immutable original-file fences only; this guard grants no native action permit.
use super::{check, Guard, Projection, StateStamp};
use crate::settings::recruit::LegacyCustody;
use fs2::FileExt;
use serde::{
    de::{self, DeserializeSeed, MapAccess, SeqAccess, Visitor},
    Deserialize, Deserializer, Serialize,
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    cell::Cell,
    collections::{BTreeMap, BTreeSet},
    fs::{self, File, OpenOptions},
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::Arc,
    time::SystemTime,
};

type Result<T> = std::result::Result<T, String>;
const MAX_RECEIPT: u64 = 128 * 1024;
const MAX_CARETAKER: u64 = 512 * 1024 * 1024;
const MAX_JOURNAL: u64 = 1024 * 1024;
const MAX_JOURNALS: usize = 4096;
const MAX_JOURNAL_TOTAL: u64 = 64 * 1024 * 1024;

fn error() -> String {
    "Original battle-pass records are invalid, changed or unresolved; no record was reset".into()
}

fn path_check(path: &Path) -> Result<()> {
    crate::accounts::no_redirect(path).map_err(|_| error())
}

#[cfg(windows)]
fn file_id(file: &File) -> Result<(u64, u64)> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION,
    };
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // The owned file handle remains valid for the duration of this call.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
        return Err(error());
    }
    Ok((
        u64::from(info.dwVolumeSerialNumber),
        (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow),
    ))
}

#[cfg(unix)]
fn file_id(file: &File) -> Result<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    let metadata = file.metadata().map_err(|_| error())?;
    Ok((metadata.dev(), metadata.ino()))
}

#[cfg(not(any(windows, unix)))]
fn file_id(_file: &File) -> Result<(u64, u64)> {
    Err("Original battle-pass file custody is unsupported on this platform".into())
}

fn open_directory(path: &Path) -> Result<File> {
    path_check(path)?;
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(0x02000000); // FILE_FLAG_BACKUP_SEMANTICS
    }
    let file = options.open(path).map_err(|_| error())?;
    if !file.metadata().map_err(|_| error())?.is_dir() {
        return Err(error());
    }
    path_check(path)?;
    Ok(file)
}

struct DirectoryFact {
    path: PathBuf,
    file: File,
    identity: (u64, u64),
}

impl DirectoryFact {
    fn capture(path: &Path) -> Result<Self> {
        let file = open_directory(path)?;
        let identity = file_id(&file)?;
        let result = Self {
            path: path.into(),
            file,
            identity,
        };
        result.verify()?;
        Ok(result)
    }

    fn verify(&self) -> Result<()> {
        let current = open_directory(&self.path)?;
        if file_id(&self.file)? != self.identity || file_id(&current)? != self.identity {
            return Err(error());
        }
        Ok(())
    }
}

struct SourceFile {
    path: PathBuf,
    file: File,
    identity: (u64, u64),
    stamp: (u64, SystemTime),
    raw: Arc<[u8]>,
    sha256: String,
}

impl SourceFile {
    fn capture(path: &Path, maximum: u64) -> Result<Option<Self>> {
        path_check(path)?;
        let mut file = match File::open(path) {
            Ok(file) => file,
            Err(cause) if cause.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(_) => return Err(error()),
        };
        let metadata = file.metadata().map_err(|_| error())?;
        if !metadata.is_file() || metadata.len() > maximum {
            return Err(error());
        }
        let identity = file_id(&file)?;
        let stamp = (metadata.len(), metadata.modified().map_err(|_| error())?);
        let mut raw = Vec::new();
        (&mut file)
            .take(maximum + 1)
            .read_to_end(&mut raw)
            .map_err(|_| error())?;
        if raw.len() as u64 != stamp.0 || raw.len() as u64 > maximum {
            return Err(error());
        }
        let fact = Self {
            path: path.into(),
            file,
            identity,
            stamp,
            sha256: format!("{:x}", Sha256::digest(&raw)),
            raw: raw.into(),
        };
        fact.verify()?;
        Ok(Some(fact))
    }

    fn verify(&self) -> Result<()> {
        path_check(&self.path)?;
        let mut current = File::open(&self.path).map_err(|_| error())?;
        let metadata = current.metadata().map_err(|_| error())?;
        if !metadata.is_file()
            || file_id(&self.file)? != self.identity
            || file_id(&current)? != self.identity
            || (metadata.len(), metadata.modified().map_err(|_| error())?) != self.stamp
        {
            return Err(error());
        }
        let mut position = 0_usize;
        let mut chunk = [0_u8; 65536];
        loop {
            let count = current.read(&mut chunk).map_err(|_| error())?;
            if count == 0 {
                break;
            }
            let end = position.checked_add(count).ok_or_else(error)?;
            if self.raw.get(position..end) != Some(&chunk[..count]) {
                return Err(error());
            }
            position = end;
        }
        let after = current.metadata().map_err(|_| error())?;
        if position != self.raw.len()
            || (after.len(), after.modified().map_err(|_| error())?) != self.stamp
            || file_id(&current)? != self.identity
        {
            return Err(error());
        }
        path_check(&self.path)
    }
}

fn verify_optional(path: &Path, original: Option<&SourceFile>) -> Result<()> {
    match original {
        Some(original) => original.verify(),
        None => {
            path_check(path)?;
            match fs::symlink_metadata(path) {
                Err(cause) if cause.kind() == std::io::ErrorKind::NotFound => Ok(()),
                _ => Err(error()),
            }
        }
    }
}

struct StrictValue(Value);
impl<'de> Deserialize<'de> for StrictValue {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        struct StrictVisitor;
        impl<'de> Visitor<'de> for StrictVisitor {
            type Value = StrictValue;
            fn expecting(&self, format: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                format.write_str("finite JSON without duplicate object keys")
            }
            fn visit_bool<E: de::Error>(self, value: bool) -> std::result::Result<Self::Value, E> {
                Ok(StrictValue(Value::Bool(value)))
            }
            fn visit_u64<E: de::Error>(self, value: u64) -> std::result::Result<Self::Value, E> {
                Ok(StrictValue(value.into()))
            }
            fn visit_i64<E: de::Error>(self, value: i64) -> std::result::Result<Self::Value, E> {
                Ok(StrictValue(value.into()))
            }
            fn visit_f64<E: de::Error>(self, value: f64) -> std::result::Result<Self::Value, E> {
                let number = serde_json::Number::from_f64(value)
                    .ok_or_else(|| E::custom("nonfinite JSON number"))?;
                Ok(StrictValue(Value::Number(number)))
            }
            fn visit_str<E: de::Error>(self, value: &str) -> std::result::Result<Self::Value, E> {
                Ok(StrictValue(Value::String(value.into())))
            }
            fn visit_string<E: de::Error>(
                self,
                value: String,
            ) -> std::result::Result<Self::Value, E> {
                Ok(StrictValue(Value::String(value)))
            }
            fn visit_none<E: de::Error>(self) -> std::result::Result<Self::Value, E> {
                Ok(StrictValue(Value::Null))
            }
            fn visit_unit<E: de::Error>(self) -> std::result::Result<Self::Value, E> {
                Ok(StrictValue(Value::Null))
            }
            fn visit_seq<A: SeqAccess<'de>>(
                self,
                mut seq: A,
            ) -> std::result::Result<Self::Value, A::Error> {
                let mut values = Vec::new();
                while let Some(value) = seq.next_element::<StrictValue>()? {
                    if values.len() >= 100000 {
                        return Err(de::Error::custom("JSON collection limit"));
                    }
                    values.push(value.0);
                }
                Ok(StrictValue(Value::Array(values)))
            }
            fn visit_map<A: MapAccess<'de>>(
                self,
                mut map: A,
            ) -> std::result::Result<Self::Value, A::Error> {
                let mut values = serde_json::Map::new();
                while let Some(key) = map.next_key::<String>()? {
                    if key.len() > 4096 || values.len() >= 100000 || values.contains_key(&key) {
                        return Err(de::Error::custom("duplicate or oversized JSON object"));
                    }
                    values.insert(key, map.next_value::<StrictValue>()?.0);
                }
                Ok(StrictValue(Value::Object(values)))
            }
        }
        deserializer.deserialize_any(StrictVisitor)
    }
}

fn strict_json(raw: &[u8]) -> Result<Value> {
    let mut deserializer = serde_json::Deserializer::from_slice(raw);
    let value = StrictValue::deserialize(&mut deserializer)
        .map_err(|_| error())?
        .0;
    deserializer.end().map_err(|_| error())?;
    Ok(value)
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Tracks {
    junior: Vec<u32>,
    senior: Vec<u32>,
}

impl Tracks {
    pub(crate) fn new(junior: Vec<u32>, senior: Vec<u32>) -> Result<Self> {
        let value = Self { junior, senior };
        if !valid_ids(&value.junior, false) || !valid_ids(&value.senior, false) {
            return Err(error());
        }
        Ok(value)
    }
    fn contains(&self, old: &Self) -> bool {
        old.junior
            .iter()
            .all(|id| self.junior.binary_search(id).is_ok())
            && old
                .senior
                .iter()
                .all(|id| self.senior.binary_search(id).is_ok())
    }
}

fn valid_ids(ids: &[u32], nonempty: bool) -> bool {
    (!nonempty || !ids.is_empty())
        && ids.iter().all(|id| (1..=65535).contains(id))
        && ids.windows(2).all(|pair| pair[0] < pair[1])
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum Stage {
    Activate,
    Claim,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct PeriodToken {
    query: u16,
    group: u32,
    end_time: u64,
    day: u64,
    stage: Stage,
    reward_id: u32,
}

impl PeriodToken {
    fn valid(&self) -> bool {
        valid_group(self.query, self.group)
            && self.end_time != 0
            && self
                .end_time
                .checked_add(28800)
                .is_some_and(|end| self.day <= end / 86400)
            && match self.stage {
                Stage::Activate => self.reward_id == 0,
                Stage::Claim => (1..=65535).contains(&self.reward_id),
            }
    }
}

fn valid_group(query: u16, group: u32) -> bool {
    query == 29331 && group > 0 || query == 29620 && group == 0
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Completed {
    query: u16,
    group: u32,
    end_time: u64,
    day: u64,
    stage: Stage,
    reward_id: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tracks: Option<Tracks>,
}

impl Completed {
    fn token(&self) -> PeriodToken {
        PeriodToken {
            query: self.query,
            group: self.group,
            end_time: self.end_time,
            day: self.day,
            stage: self.stage.clone(),
            reward_id: self.reward_id,
        }
    }
    fn valid(&self) -> bool {
        self.stage == Stage::Claim
            && self.token().valid()
            && self.tracks.as_ref().is_none_or(|tracks| {
                valid_ids(&tracks.junior, false)
                    && valid_ids(&tracks.senior, false)
                    && (tracks.junior.contains(&self.reward_id)
                        || tracks.senior.contains(&self.reward_id))
            })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Receipt {
    version: u8,
    role: (u32, String),
    pending: Option<PeriodToken>,
    completed: BTreeMap<String, Completed>,
}

impl Receipt {
    fn empty(rid: u32, server: &str) -> Self {
        Self {
            version: 1,
            role: (rid, server.into()),
            pending: None,
            completed: BTreeMap::new(),
        }
    }
    fn parse(raw: &[u8], rid: u32, server: &str) -> Result<Self> {
        let value = strict_json(raw)?;
        if !exact_fields(&value, &["version", "role", "pending", "completed"]) {
            return Err(error());
        }
        if value["completed"]
            .as_object()
            .ok_or_else(error)?
            .values()
            .any(|row| row.get("tracks").is_some_and(|tracks| !tracks.is_object()))
        {
            return Err(error());
        }
        let receipt: Self = serde_json::from_value(value).map_err(|_| error())?;
        if receipt.version != 1
            || receipt.role != (rid, server.into())
            || receipt.pending.as_ref().is_some_and(|token| !token.valid())
            || receipt.completed.iter().any(|(key, value)| {
                !["29331", "29620"].contains(&key.as_str())
                    || key != &value.query.to_string()
                    || !value.valid()
            })
        {
            return Err(error());
        }
        Ok(receipt)
    }
}

pub(crate) fn python_role_json(rid: u32, server: &str) -> Result<String> {
    if rid == 0 || server.is_empty() || server.len() > 4096 {
        return Err(error());
    }
    let encoded = serde_json::to_string(server).map_err(|_| error())?;
    let mut ascii = String::new();
    for character in encoded.chars() {
        if character.is_ascii() && character != '\u{7f}' {
            ascii.push(character);
        } else {
            for unit in character.encode_utf16(&mut [0; 2]) {
                ascii.push_str(&format!("\\u{unit:04x}"));
            }
        }
    }
    Ok(format!("[{rid}, {ascii}]"))
}

pub(crate) fn receipt_key(rid: u32, server: &str) -> Result<String> {
    Ok(format!(
        "{:x}",
        Sha256::digest(python_role_json(rid, server)?.as_bytes())
    ))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mode {
    Preview,
    Execute,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Entry {
    Canonical,
    NativeHoliday,
}

fn check_projection(value: &Value, identity: &str, entry: Entry, mode: Mode) -> Result<()> {
    if mode == Mode::Execute {
        check(value, identity, "battlepass")?;
        if entry == Entry::NativeHoliday {
            check(value, identity, "actclaim")?;
            check(value, identity, "festival")?;
        }
    } else {
        // Validate the captured projection's schema without turning pending into read denial.
        if value["schema"].as_u64() != Some(1)
            || !value["enabled"].is_boolean()
            || !value["roles"].is_object()
        {
            return Err(error());
        }
        if let Some(row) = value["roles"].get(identity) {
            if !row.is_object() {
                return Err(error());
            }
        }
    }
    Ok(())
}

struct OwnedSentinel {
    owner: File,
    original: SourceFile,
    parent: DirectoryFact,
    poisoned: Cell<bool>,
}

impl OwnedSentinel {
    fn create(path: &Path) -> Result<Self> {
        path_check(path)?;
        let parent = DirectoryFact::capture(path.parent().ok_or_else(error)?)?;
        let mut options = OpenOptions::new();
        options.read(true).write(true).create_new(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            // Retain delete rights but deny external writes/rename/delete while owned.
            options.access_mode(0xc0010000).share_mode(0x00000001);
        }
        let mut owner = options.open(path).map_err(|_| {
            "Original role has a running or crash-left battle-pass sentinel".to_string()
        })?;
        let token = format!("native-battlepass:{}\n", uuid::Uuid::new_v4());
        owner.write_all(token.as_bytes()).map_err(|_| error())?;
        owner.sync_all().map_err(|_| error())?;
        owner.seek(SeekFrom::Start(0)).map_err(|_| error())?;
        let original = SourceFile::capture(path, 4096)?.ok_or_else(error)?;
        if file_id(&owner)? != original.identity {
            return Err(error());
        }
        let sentinel = Self {
            owner,
            original,
            parent,
            poisoned: Cell::new(false),
        };
        sentinel.verify()?;
        Ok(sentinel)
    }

    fn verify(&self) -> Result<()> {
        let result = (|| {
            self.parent.verify()?;
            self.original.verify()?;
            if file_id(&self.owner)? != self.original.identity {
                return Err(error());
            }
            Ok(())
        })();
        if result.is_err() {
            self.poisoned.set(true);
        }
        result
    }
}

impl Drop for OwnedSentinel {
    fn drop(&mut self) {
        if self.poisoned.get() || self.verify().is_err() {
            return;
        }
        #[cfg(windows)]
        {
            use std::os::windows::io::AsRawHandle;
            use windows_sys::Win32::Storage::FileSystem::SetFileInformationByHandle;
            let delete: u8 = 1; // FILE_DISPOSITION_INFO::DeleteFile
                                // FileDispositionInfo is4; deletion targets the owned handle, never a reopened path.
            let _ = unsafe {
                SetFileInformationByHandle(
                    self.owner.as_raw_handle(),
                    4,
                    &delete as *const u8 as *const core::ffi::c_void,
                    1,
                )
            };
        }
        // There is no portable identity-conditional unlink. Other platforms retain the fence.
    }
}

struct EvidenceCatalog {
    root_path: PathBuf,
    role_path: PathBuf,
    root: Option<DirectoryFact>,
    role: Option<DirectoryFact>,
    files: Vec<SourceFile>,
}

fn directory_if_present(path: &Path) -> Result<Option<DirectoryFact>> {
    path_check(path)?;
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_dir() => DirectoryFact::capture(path).map(Some),
        Err(cause) if cause.kind() == std::io::ErrorKind::NotFound => Ok(None),
        _ => Err(error()),
    }
}

fn journal_paths(path: &Path) -> Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    for item in fs::read_dir(path).map_err(|_| error())? {
        let item = item.map_err(|_| error())?;
        let path = item.path();
        path_check(&path)?;
        let kind = item.file_type().map_err(|_| error())?;
        if kind.is_symlink() || !kind.is_file() {
            return Err(error());
        }
        if path.extension().and_then(|value| value.to_str()) == Some("json") {
            if files.len() >= MAX_JOURNALS {
                return Err(error());
            }
            files.push(path);
        }
    }
    files.sort();
    Ok(files)
}

impl EvidenceCatalog {
    fn capture(receipt_folder: &Path, key: &str) -> Result<Self> {
        let root_path = receipt_folder.join("evidence");
        let role_path = root_path.join(key);
        let root = directory_if_present(&root_path)?;
        let role = directory_if_present(&role_path)?;
        let mut files = Vec::new();
        let mut total = 0_u64;
        if role.is_some() {
            for path in journal_paths(&role_path)? {
                let file = SourceFile::capture(&path, MAX_JOURNAL)?.ok_or_else(error)?;
                total = total.checked_add(file.stamp.0).ok_or_else(error)?;
                if total > MAX_JOURNAL_TOTAL {
                    return Err(error());
                }
                // Duplicate/nonfinite/malformed JSON never becomes a recovery candidate.
                strict_json(&file.raw)?;
                files.push(file);
            }
        }
        let value = Self {
            root_path,
            role_path,
            root,
            role,
            files,
        };
        value.verify()?;
        Ok(value)
    }

    fn verify(&self) -> Result<()> {
        for (path, fact) in [
            (&self.root_path, self.root.as_ref()),
            (&self.role_path, self.role.as_ref()),
        ] {
            match fact {
                Some(fact) => fact.verify()?,
                None => {
                    if directory_if_present(path)?.is_some() {
                        return Err(error());
                    }
                }
            }
        }
        let current = if self.role.is_some() {
            journal_paths(&self.role_path)?
        } else {
            vec![]
        };
        if current
            != self
                .files
                .iter()
                .map(|file| file.path.clone())
                .collect::<Vec<_>>()
        {
            return Err(error());
        }
        for file in &self.files {
            file.verify()?;
        }
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LegacyPlan {
    query: u16,
    unlock: Option<u16>,
    group: u32,
    cost: u64,
    #[serde(rename = "rewardIds")]
    reward_ids: Vec<u32>,
    items: BTreeMap<String, u64>,
    #[serde(rename = "diamondReturn")]
    diamond_return: u64,
    policy: String,
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct LegacyState {
    end_time: u32,
    #[serde(default)]
    group_id: Option<u32>,
    activity: u32,
    junior_status: u8,
    senior_status: u8,
    reward_list: Vec<LegacyTier>,
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct LegacyTier {
    reward_id: u32,
    status1: u8,
    status2: u8,
}

impl LegacyState {
    fn parse(value: &Value, query: u16, group: u32) -> Result<Self> {
        let mut fields = vec![
            "end_time",
            "activity",
            "junior_status",
            "senior_status",
            "reward_list",
        ];
        if query == 29331 {
            fields.push("group_id");
        }
        if !exact_fields(value, &fields) {
            return Err(error());
        }
        let state: Self = serde_json::from_value(value.clone()).map_err(|_| error())?;
        if state.end_time == 0
            || state.junior_status > 1
            || state.senior_status > 1
            || (query == 29331 && state.group_id != Some(group))
            || (query == 29620 && state.group_id.is_some())
            || !valid_group(query, group)
        {
            return Err(error());
        }
        let mut seen = BTreeSet::new();
        let mut previous = 0;
        for row in &state.reward_list {
            if row.reward_id == 0
                || row.reward_id > 65535
                || row.reward_id <= previous
                || !seen.insert(row.reward_id)
                || row.status1 > 1
                || row.status2 > 1
                || state.junior_status == 0 && row.status1 != 0
                || state.senior_status == 0 && row.status2 != 0
            {
                return Err(error());
            }
            previous = row.reward_id;
        }
        Ok(state)
    }
    fn tracks(&self) -> Tracks {
        let mut junior = Vec::new();
        let mut senior = Vec::new();
        for row in &self.reward_list {
            if row.status1 == 1 {
                junior.push(row.reward_id);
            }
            if row.status2 == 1 {
                senior.push(row.reward_id);
            }
        }
        junior.sort_unstable();
        senior.sort_unstable();
        Tracks { junior, senior }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Journal {
    version: u8,
    role: (u32, String),
    plan: LegacyPlan,
    before: Value,
    #[serde(rename = "beforeResources")]
    before_resources: Value,
    events: Vec<Value>,
}

impl Journal {
    fn parse(value: Value) -> Result<Self> {
        if !exact_fields(
            &value,
            &[
                "version",
                "role",
                "plan",
                "before",
                "beforeResources",
                "events",
            ],
        ) || !exact_fields(
            &value["plan"],
            &[
                "query",
                "unlock",
                "group",
                "cost",
                "rewardIds",
                "items",
                "diamondReturn",
                "policy",
            ],
        ) {
            return Err(error());
        }
        serde_json::from_value(value).map_err(|_| error())
    }
}

fn exact_fields(value: &Value, fields: &[&str]) -> bool {
    value.as_object().is_some_and(|object| {
        object.len() == fields.len() && fields.iter().all(|field| object.contains_key(*field))
    })
}

fn valid_resources(value: &Value) -> bool {
    if !exact_fields(value, &["items", "money", "holiday"]) {
        return false;
    }
    for key in ["items", "holiday"] {
        let Some(values) = value[key].as_object() else {
            return false;
        };
        if values.iter().any(|(bid, amount)| {
            bid.parse::<u32>()
                .ok()
                .is_none_or(|id| id == 0 || id.to_string() != *bid)
                || amount.as_u64().is_none()
        }) {
            return false;
        }
    }
    let Some(money) = value["money"].as_object() else {
        return false;
    };
    if ["lev", "coin", "activity", "gold", "red_gold"]
        .iter()
        .any(|key| !money.contains_key(*key))
    {
        return false;
    }
    let Ok(codec) = crate::codec::Codec::bundled() else {
        return false;
    };
    let Some(native_fields) = codec.schema.recv.get("10302") else {
        return false;
    };
    money.iter().all(|(key, value)| {
        native_fields.iter().any(|field| field.name == *key)
            && value.as_u64().is_some_and(|amount| {
                amount
                    <= if ["lev", "activity", "fj_activity"].contains(&key.as_str()) {
                        u64::from(u16::MAX)
                    } else {
                        u64::from(u32::MAX)
                    }
            })
    })
}

fn diamonds(value: &Value) -> Result<u64> {
    value["money"]["gold"]
        .as_u64()
        .ok_or_else(error)?
        .checked_add(value["money"]["red_gold"].as_u64().ok_or_else(error)?)
        .ok_or_else(error)
}

fn resource_amount(
    value: &Value,
    other: &Value,
    fields: &BTreeMap<String, String>,
    bid: &str,
) -> Result<u64> {
    if let Some(field) = fields.get(bid) {
        return value["money"]
            .get(field)
            .and_then(Value::as_u64)
            .ok_or_else(error);
    }
    let pool = if value["holiday"].get(bid).is_some() || other["holiday"].get(bid).is_some() {
        "holiday"
    } else {
        "items"
    };
    Ok(value[pool].get(bid).and_then(Value::as_u64).unwrap_or(0))
}

fn delivered(before: &Value, after: &Value, plan: &LegacyPlan) -> Result<()> {
    if !valid_resources(before) || !valid_resources(after) {
        return Err(error());
    }
    let minimum = diamonds(before)?
        .checked_sub(plan.cost)
        .and_then(|value| value.checked_add(plan.diamond_return))
        .ok_or_else(error)?;
    if diamonds(after)? < minimum {
        return Err(error());
    }
    for pool in ["items", "holiday"] {
        for (bid, count) in before[pool].as_object().ok_or_else(error)? {
            if after[pool].get(bid).and_then(Value::as_u64).unwrap_or(0)
                < count.as_u64().ok_or_else(error)?
            {
                return Err(error());
            }
        }
    }
    let fields: BTreeMap<String, String> =
        serde_json::from_str(include_str!("../../../data/asset-labels.json"))
            .map_err(|_| error())?;
    for (bid, count) in &plan.items {
        if bid == "3" {
            continue;
        }
        let minimum = resource_amount(before, after, &fields, bid)?
            .checked_add(*count)
            .ok_or_else(error)?;
        if resource_amount(after, before, &fields, bid)? < minimum {
            return Err(error());
        }
    }
    Ok(())
}

fn event(value: &Value, kind: &str, extras: &[&str], previous_time: &mut u64) -> Result<u64> {
    let mut fields = vec!["kind", "serverTime"];
    fields.extend_from_slice(extras);
    let time = value["serverTime"].as_u64().ok_or_else(error)?;
    if !exact_fields(value, &fields)
        || value["kind"].as_str() != Some(kind)
        || time < *previous_time
    {
        return Err(error());
    }
    *previous_time = time;
    Ok(time)
}

fn event_token(value: &Value, wanted: &PeriodToken, time: u64) -> Result<()> {
    let token: PeriodToken = serde_json::from_value(value.clone()).map_err(|_| error())?;
    if token != *wanted
        || !token.valid()
        || time
            .checked_add(28800)
            .is_none_or(|time| time / 86400 != token.day)
    {
        return Err(error());
    }
    Ok(())
}

fn ack(value: &Value) -> bool {
    exact_fields(value, &["flag", "msg"])
        && value["flag"].as_u64() == Some(1)
        && value["msg"].is_string()
}

fn recovery(journal: &Journal, rid: u32, server: &str, previous: &Completed) -> Result<Tracks> {
    let plan = &journal.plan;
    if journal.version != 1
        || journal.role != (rid, server.into())
        || plan.query != previous.query
        || plan.group != previous.group
        || !valid_ids(&plan.reward_ids, true)
        || plan.reward_ids.len() > 50
        || plan.reward_ids.last() != Some(&previous.reward_id)
        || plan.cost > 10000
        || plan.items.is_empty()
        || plan.items.iter().any(|(bid, amount)| {
            bid.parse::<u32>()
                .ok()
                .is_none_or(|id| id == 0 || id.to_string() != *bid)
                || *amount == 0
        })
        || plan.diamond_return != plan.items.get("3").copied().unwrap_or(0)
        || !valid_resources(&journal.before_resources)
    {
        return Err(error());
    }
    let activated = plan.cost > 0;
    if (activated && plan.unlock != Some(if plan.query == 29331 { 29332 } else { 29621 }))
        || (!activated && plan.unlock.is_some())
        || (activated
            && !["immediate-diamond-return", "user-authorized-meme-resources"]
                .contains(&plan.policy.as_str()))
        || (!activated
            && ![
                "already-unlocked-earned-junior",
                "already-unlocked-earned-tracks",
            ]
            .contains(&plan.policy.as_str()))
    {
        return Err(error());
    }
    if activated
        && (plan.policy == "user-authorized-meme-resources" && plan.query != 29620
            || plan.policy == "immediate-diamond-return"
                && (plan.diamond_return < plan.cost
                    || plan.diamond_return == plan.cost
                        && !plan.items.keys().any(|bid| bid != "3")))
    {
        return Err(error());
    }
    let mut state = LegacyState::parse(&journal.before, plan.query, plan.group)?;
    let mut index = 0_usize;
    let mut time = 0_u64;
    let mut state_time_lower_bound = None::<u64>;
    let token_for = |stage, reward_id| PeriodToken {
        query: previous.query,
        group: previous.group,
        end_time: previous.end_time,
        day: previous.day,
        stage,
        reward_id,
    };
    let get = |index| journal.events.get(index).ok_or_else(error);
    if activated {
        let token = token_for(Stage::Activate, 0);
        let reserve = get(index)?;
        index += 1;
        let at = event(reserve, "reserved", &["token"], &mut time)?;
        event_token(&reserve["token"], &token, at)?;
        let activation_ack = get(index)?;
        index += 1;
        let ack_at = event(activation_ack, "activation-ack", &["reply"], &mut time)?;
        if !ack(&activation_ack["reply"]) {
            return Err(error());
        }
        let verified = get(index)?;
        index += 1;
        let at = event(
            verified,
            "activation-verified",
            &["state", "resources"],
            &mut time,
        )?;
        let next = LegacyState::parse(&verified["state"], plan.query, plan.group)?;
        if state.junior_status != 0
            || next.junior_status != 1
            || next.end_time > state.end_time
            || state.senior_status != next.senior_status
            || state.activity != next.activity
            || state.group_id != next.group_id
            || !same_tiers(&state.reward_list, &next.reward_list)
            || !valid_resources(&verified["resources"])
            || diamonds(&journal.before_resources)?.checked_sub(plan.cost)
                != Some(diamonds(&verified["resources"])?)
        {
            return Err(error());
        }
        // The original serializer logs this event after debit-inventory reads.
        // Its state was observed between the ACK event and this later event.
        let state_bound = bounded_state_time(ack_at, at, next.end_time, previous.end_time)?;
        state = next;
        state_time_lower_bound = Some(state_bound);
    }
    for &id in &plan.reward_ids {
        let token = token_for(Stage::Claim, id);
        let reserve = get(index)?;
        index += 1;
        let at = event(reserve, "reserved", &["token"], &mut time)?;
        event_token(&reserve["token"], &token, at)?;
        let claim_ack = get(index)?;
        index += 1;
        let at = event(claim_ack, "claim-ack", &["token", "reply"], &mut time)?;
        event_token(&claim_ack["token"], &token, at)?;
        if !ack(&claim_ack["reply"]) {
            return Err(error());
        }
        let verified = get(index)?;
        index += 1;
        let at = event(verified, "claim-verified", &["token", "state"], &mut time)?;
        event_token(&verified["token"], &token, at)?;
        let next = LegacyState::parse(&verified["state"], plan.query, plan.group)?;
        if !exact_claim(&state, &next, id)
            || !deadline_matches(at, next.end_time, previous.end_time)
            || state_time_lower_bound.is_some_and(|before| {
                next.end_time > state.end_time
                    || u64::from(state.end_time - next.end_time)
                        > at.saturating_sub(before).saturating_add(3)
            })
        {
            return Err(error());
        }
        state = next;
        state_time_lower_bound = Some(at);
    }
    let delivery = get(index)?;
    index += 1;
    event(
        delivery,
        "delivery-verified",
        &["resources", "confirmedClaims", "verifiedResourceDelivery"],
        &mut time,
    )?;
    if !valid_resources(&delivery["resources"])
        || delivery["verifiedResourceDelivery"] != true
        || delivery["confirmedClaims"].as_u64() != Some(plan.reward_ids.len() as u64)
    {
        return Err(error());
    }
    delivered(&journal.before_resources, &delivery["resources"], plan)?;
    let completed = get(index)?;
    index += 1;
    event(
        completed,
        "completed",
        &["confirmedClaims", "verifiedResourceDelivery"],
        &mut time,
    )?;
    if completed["verifiedResourceDelivery"] != true
        || completed["confirmedClaims"].as_u64() != Some(plan.reward_ids.len() as u64)
        || index != journal.events.len()
    {
        return Err(error());
    }
    Ok(state.tracks())
}

fn deadline_matches(now: u64, remaining: u32, deadline: u64) -> bool {
    now.checked_add(u64::from(remaining))
        .is_some_and(|end| end.abs_diff(deadline) <= 3)
}

fn bounded_state_time(ack_at: u64, event_at: u64, remaining: u32, deadline: u64) -> Result<u64> {
    let center = deadline
        .checked_sub(u64::from(remaining))
        .ok_or_else(error)?;
    let lower = ack_at.max(center.saturating_sub(3));
    let upper = event_at.min(center.checked_add(3).ok_or_else(error)?);
    if lower > upper {
        return Err(error());
    }
    Ok(lower)
}

fn same_tiers(before: &[LegacyTier], after: &[LegacyTier]) -> bool {
    before.len() == after.len()
        && before.iter().zip(after).all(|(a, b)| {
            a.reward_id == b.reward_id && a.status1 == b.status1 && a.status2 == b.status2
        })
}

fn exact_claim(before: &LegacyState, after: &LegacyState, id: u32) -> bool {
    if before.activity != after.activity
        || before.group_id != after.group_id
        || before.junior_status != after.junior_status
        || before.senior_status != after.senior_status
        || before.reward_list.len() != after.reward_list.len()
        || after.end_time == 0
        || after.end_time > before.end_time
    {
        return false;
    }
    let mut changed = false;
    for (a, b) in before.reward_list.iter().zip(&after.reward_list) {
        if a.reward_id != b.reward_id {
            return false;
        }
        let first = if a.reward_id == id && before.junior_status == 1 {
            1
        } else {
            a.status1
        };
        let second = if a.reward_id == id && before.senior_status == 1 {
            1
        } else {
            a.status2
        };
        if b.status1 != first || b.status2 != second {
            return false;
        }
        changed |= a.status1 != b.status1 || a.status2 != b.status2;
    }
    changed
}

/// Caller observations are not authenticated native state or an execution permit.
pub(crate) struct CompletionInput<'a> {
    pub(crate) query: u16,
    pub(crate) group: u32,
    pub(crate) absolute_deadline: u64,
    pub(crate) junior_owned: bool,
    pub(crate) current_claimed: &'a Tracks,
    pub(crate) planned_reward_ids: &'a [u32],
    pub(crate) activate_junior: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum CompletionObservation {
    NoPrevious,
    LaterPeriod,
    TracksCompatible { recovered_from_journal: bool },
    HigherTiersOnly,
}

pub(crate) struct PassGuard {
    caretaker: Guard,
    folder: DirectoryFact,
    workspace: Option<LegacyCustody>,
    caretaker_lock_identity: (u64, u64),
    caretaker_source: Option<SourceFile>,
    receipt_folder_path: PathBuf,
    receipt_folder: Option<DirectoryFact>,
    receipt_path: PathBuf,
    receipt_source: Option<SourceFile>,
    receipt: Receipt,
    journals: Option<EvidenceCatalog>,
    mode: Mode,
    entry: Entry,
    sentinel: Option<OwnedSentinel>,
    preview_sentinel: Option<SourceFile>,
}

impl PassGuard {
    pub(crate) fn acquire(
        folder: &Path,
        identity: &str,
        rid: u32,
        server: &str,
        mode: Mode,
        entry: Entry,
    ) -> Result<Self> {
        Self::acquire_owned(folder, identity, rid, server, mode, entry, None)
    }

    pub(crate) fn acquire_holiday(
        folder: &Path,
        identity: &str,
        rid: u32,
        server: &str,
        mode: Mode,
        workspace: Option<&crate::settings::festivalclaim::Original>,
    ) -> Result<Self> {
        if let Some(original) = workspace {
            if !original.is_local_workspace() || original.source() != Some(folder) {
                return Err(error());
            }
            if !crate::spending::is_full_approval_active() { original.current()?; }
            let check = |owner: &LegacyCustody| original.check_workspace_owner(owner);
            Self::acquire_owned(folder, identity, rid, server, mode, Entry::NativeHoliday, Some(&check))
        } else {
            Self::acquire(folder, identity, rid, server, mode, Entry::NativeHoliday)
        }
    }

    pub(crate) fn acquire_settings(
        original: &crate::settings::battlepass::Original,
        identity: &str,
        rid: u32,
        server: &str,
        mode: Mode,
        entry: Entry,
    ) -> Result<Self> {
        let folder = original.source().ok_or_else(error)?;
        if !original.is_local_workspace() {
            return Self::acquire(folder, identity, rid, server, mode, entry);
        }
        if !crate::spending::is_full_approval_active() { original.recheck()?; }
        let check = |owner: &LegacyCustody| original.check_workspace_owner(owner);
        Self::acquire_owned(folder, identity, rid, server, mode, entry, Some(&check))
    }

    fn acquire_owned(
        folder: &Path,
        identity: &str,
        rid: u32,
        server: &str,
        mode: Mode,
        entry: Entry,
        verify_workspace: Option<&dyn Fn(&LegacyCustody) -> Result<()>>,
    ) -> Result<Self> {
        if identity.len() != 64
            || !identity
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        {
            return Err(error());
        }
        let key = receipt_key(rid, server)?;
        let folder_fact = DirectoryFact::capture(folder)?;
        let caretaker_lock = folder.join("unattended.lock");
        path_check(&caretaker_lock)?;
        let mut options = OpenOptions::new();
        options
            .read(true)
            .write(mode == Mode::Execute)
            .create(mode == Mode::Execute && verify_workspace.is_none())
            .truncate(false);
        let file = options.open(&caretaker_lock).map_err(|_| {
            if mode == Mode::Preview {
                "Original caretaker lock is unavailable; preview creates no lock file".to_string()
            } else {
                "Original caretaker lock is unavailable".to_string()
            }
        })?;
        if !file.metadata().map_err(|_| error())?.is_file() {
            return Err(error());
        }
        FileExt::try_lock_shared(&file)
            .map_err(|_| "Original caretaker owns this battle-pass flow".to_string())?;
        let workspace = verify_workspace.filter(|_| !crate::spending::is_full_approval_active()).map(|verify| {
            let workspace = LegacyCustody::capture(folder, &file)?;
            verify(&workspace)?;
            Ok::<_, String>(workspace)
        }).transpose()?;
        let caretaker_lock_identity = file_id(&file)?;
        let current_lock = File::open(&caretaker_lock).map_err(|_| error())?;
        if file_id(&current_lock)? != caretaker_lock_identity {
            return Err(error());
        }
        path_check(&caretaker_lock)?;
        let statepath = folder.join("unattended.json");
        let caretaker_source = SourceFile::capture(&statepath, MAX_CARETAKER)?;
        let projection = match caretaker_source.as_ref() {
            Some(source) => {
                let raw = source
                    .raw
                    .strip_prefix(&[0xef, 0xbb, 0xbf])
                    .unwrap_or(&source.raw);
                let mut deserializer = serde_json::Deserializer::from_slice(raw);
                let projection = Projection { identity, part: 0 }
                    .deserialize(&mut deserializer)
                    .map_err(|_| error())?;
                deserializer.end().map_err(|_| error())?;
                if !crate::spending::is_full_approval_active() { check_projection(&projection, identity, entry, mode)?; }
                Some(projection)
            }
            None => None,
        };
        let caretaker = Guard {
            _file: file,
            folder: folder.into(),
            identity: identity.into(),
            projection,
            stamp: StateStamp {
                observed: caretaker_source.as_ref().map(|source| source.stamp),
                applied: None,
            },
        };
        let receipt_folder_path = folder.join("pass_unlock_receipts");
        let mut receipt_folder = directory_if_present(&receipt_folder_path)?;
        let receipt_path = receipt_folder_path.join(format!("{key}.json"));
        let receipt_source = SourceFile::capture(&receipt_path, MAX_RECEIPT)?;
        let receipt = match receipt_source.as_ref() {
            Some(file) => match Receipt::parse(&file.raw, rid, server) { Ok(receipt) => receipt, Err(_) if crate::spending::is_full_approval_active() => Receipt::empty(rid, server), Err(err) => return Err(err) },
            None => Receipt::empty(rid, server),
        };
        if !crate::spending::is_full_approval_active() && mode == Mode::Execute && receipt.pending.is_some() {
            return Err(
                "Original battle-pass pending blocks every execution family before server I/O"
                    .into(),
            );
        }
        let journals = if !crate::spending::is_full_approval_active() && receipt
            .completed
            .values()
            .any(|previous| previous.tracks.is_none())
        {
            Some(EvidenceCatalog::capture(&receipt_folder_path, &key)?)
        } else {
            None
        };
        let lockpath = receipt_path.with_extension("lock");
        let (sentinel, preview_sentinel) = if mode == Mode::Execute {
            if receipt_folder.is_none() {
                fs::create_dir(&receipt_folder_path).map_err(|_| error())?;
                receipt_folder = Some(DirectoryFact::capture(&receipt_folder_path)?);
            }
            (Some(OwnedSentinel::create(&lockpath)?), None)
        } else {
            (None, SourceFile::capture(&lockpath, 4096)?)
        };
        let guard = Self {
            caretaker,
            folder: folder_fact,
            workspace,
            caretaker_lock_identity,
            caretaker_source,
            receipt_folder_path,
            receipt_folder,
            receipt_path,
            receipt_source,
            receipt,
            journals,
            mode,
            entry,
            sentinel,
            preview_sentinel,
        };
        guard.check()?;
        Ok(guard)
    }

    pub(crate) fn check(&self) -> Result<()> {
        if crate::spending::is_full_approval_active() { return Ok(()); }
        if let Some(workspace) = &self.workspace { workspace.current()?; }
        self.folder.verify()?;
        let lockpath = self.caretaker.folder.join("unattended.lock");
        path_check(&lockpath)?;
        let current = File::open(&lockpath).map_err(|_| error())?;
        if file_id(&self.caretaker._file)? != self.caretaker_lock_identity
            || file_id(&current)? != self.caretaker_lock_identity
            || !current.metadata().map_err(|_| error())?.is_file()
        {
            return Err(error());
        }
        verify_optional(
            &self.caretaker.folder.join("unattended.json"),
            self.caretaker_source.as_ref(),
        )?;
        if let Some(value) = &self.caretaker.projection {
            check_projection(value, &self.caretaker.identity, self.entry, self.mode)?;
        }
        match &self.receipt_folder {
            Some(folder) => folder.verify()?,
            None => {
                if directory_if_present(&self.receipt_folder_path)?.is_some() {
                    return Err(error());
                }
            }
        }
        verify_optional(&self.receipt_path, self.receipt_source.as_ref())?;
        if let Some(journals) = &self.journals {
            journals.verify()?;
        }
        if let Some(sentinel) = &self.sentinel {
            sentinel.verify()?;
        }
        if self.mode == Mode::Preview {
            verify_optional(
                &self.receipt_path.with_extension("lock"),
                self.preview_sentinel.as_ref(),
            )?;
        }
        Ok(())
    }

    pub(crate) fn source(&self) -> &Path {
        &self.caretaker.folder
    }
    pub(crate) fn mode(&self) -> Mode {
        self.mode
    }

    /// The future owner calls this on unresolved native work; retention is irreversible.
    pub(crate) fn retain_sentinel(&self) {
        if let Some(sentinel) = &self.sentinel {
            sentinel.poisoned.set(true);
        }
    }

    pub(crate) fn evidence(&self) -> Value {
        json!({
            "kind":"legacy-battlepass-file-fence",
            "mode":if self.mode == Mode::Preview {"preview"} else {"execute"},
            "entry":if self.entry == Entry::Canonical {"battlepass"} else {"actclaim-native-holiday"},
            "role":{"rid":self.receipt.role.0,"server":self.receipt.role.1},
            "receiptKey":self.receipt_path.file_stem().and_then(|name|name.to_str()),
            "caretakerSha256":self.caretaker_source.as_ref().map(|source| &source.sha256),
            "receiptSha256":self.receipt_source.as_ref().map(|source| &source.sha256),
            "pending":self.receipt.pending,
            "journals":self.journals.as_ref().map(|catalog|catalog.files.iter().map(|file|json!({
                "file":file.path.file_name().and_then(|name|name.to_str()),
                "sha256":file.sha256
            })).collect::<Vec<_>>()).unwrap_or_default(),
            "nativeAuthority":false
        })
    }

    pub(crate) fn check_completion(
        &self,
        input: CompletionInput<'_>,
    ) -> Result<CompletionObservation> {
        self.check()?;
        if !valid_group(input.query, input.group)
            || input.absolute_deadline == 0
            || !valid_ids(input.planned_reward_ids, true)
            || input.planned_reward_ids.len() > 50
            || !valid_ids(&input.current_claimed.junior, false)
            || !valid_ids(&input.current_claimed.senior, false)
            || input.activate_junior && input.junior_owned
        {
            return Err(error());
        }
        if crate::spending::is_full_approval_active() { return Ok(CompletionObservation::NoPrevious); }
        let Some(previous) = self.receipt.completed.get(&input.query.to_string()) else {
            return Ok(CompletionObservation::NoPrevious);
        };
        if input.absolute_deadline > previous.end_time.saturating_add(3) {
            return Ok(CompletionObservation::LaterPeriod);
        }
        if input.absolute_deadline.abs_diff(previous.end_time) > 3 || input.group != previous.group
        {
            return Err(
                "Original completed battle-pass period conflicts with this observation".into(),
            );
        }
        let mut recovered = false;
        let tracks = match previous.tracks.as_ref() {
            Some(tracks) => Some(tracks.clone()),
            None => {
                let mut matches = Vec::new();
                if let Some(catalog) = &self.journals {
                    for file in &catalog.files {
                        let value = strict_json(&file.raw)?;
                        let journal = Journal::parse(value);
                        if let Ok(journal) = journal {
                            if let Ok(tracks) = recovery(
                                &journal,
                                self.receipt.role.0,
                                &self.receipt.role.1,
                                previous,
                            ) {
                                matches.push(tracks);
                            }
                        }
                    }
                }
                recovered = matches.len() == 1;
                if recovered {
                    matches.pop()
                } else {
                    None
                }
            }
        };
        match tracks {
            Some(tracks) => {
                if !input.current_claimed.contains(&tracks)
                    || input.activate_junior && !tracks.junior.is_empty()
                {
                    return Err("Original completed battle-pass tracks rolled back or junior was already delivered".into());
                }
                Ok(CompletionObservation::TracksCompatible {
                    recovered_from_journal: recovered,
                })
            }
            None => {
                if input.activate_junior
                    || input
                        .planned_reward_ids
                        .iter()
                        .any(|id| *id <= previous.reward_id)
                {
                    return Err(
                        "Original lower-tier completion lacks one unique complete delivery journal"
                            .into(),
                    );
                }
                Ok(CompletionObservation::HigherTiersOnly)
            }
        }
    }
}

#[cfg(test)]
#[path = "pass_guard_tests.rs"]
mod tests;

#[path="battlepass_historical_v8.rs"]
mod complete_daily_v8;
pub(crate) use complete_daily_v8::HistoricalPassFenceV8;
impl PassGuard {
    pub(crate) fn actchain_historical(
        original: &crate::settings::festivalclaim::Original,
        identity: &str,
        rid: u32,
        server: &str,
    ) -> Result<Option<Self>> {
        let folder = original.source().ok_or_else(error)?;
        let guard = if original.is_local_workspace() {
            let verify = |owner: &LegacyCustody| original.check_workspace_owner(owner);
            Self::acquire_owned(folder, identity, rid, server, Mode::Preview, Entry::Canonical, Some(&verify))?
        } else {
            Self::acquire(folder, identity, rid, server, Mode::Preview, Entry::Canonical)?
        };
        guard.check()?;
        Ok((!crate::spending::is_full_approval_active() && guard.receipt.pending.is_some()).then_some(guard))
    }
}
