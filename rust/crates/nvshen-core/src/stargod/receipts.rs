use super::{domain::*, Error, Result};
use fs2::FileExt;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
};

const MAX_RECEIPT: u64 = 4 * 1024 * 1024;
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Status {
    Pending,
    Applied,
    Restoring,
    Restored,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Receipt {
    pub schema: u8,
    pub identity: Identity,
    pub partner: u32,
    pub target: u32,
    pub copies: u32,
    pub status: Status,
    pub before: Equipment,
    pub operations: Vec<Operation>,
    pub attempted: usize,
    pub confirmed: usize,
    pub states: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub combination: Option<Vec<[u32; 2]>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recovery_observation: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub restore_operations: Vec<Operation>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restore_origin: Option<String>,
    #[serde(default)]
    pub restore_attempted: usize,
    #[serde(default)]
    pub restore_confirmed: usize,
    #[serde(default, flatten)]
    pub extensions: BTreeMap<String, Value>,
}
impl Receipt {
    pub(crate) fn new(snapshot: &Snapshot, plan: &Plan) -> Self {
        Self {
            schema: 1,
            identity: plan.identity.clone(),
            partner: plan.selection.partner,
            target: plan.selection.combination[0][0],
            copies: plan.selection.combination[0][1],
            status: Status::Pending,
            before: snapshot.equipment.clone(),
            operations: plan.operations.clone(),
            attempted: 0,
            confirmed: 0,
            states: vec![plan.before.clone()],
            combination: Some(plan.selection.combination.clone()),
            recovery_observation: None,
            restore_operations: Vec::new(),
            restore_origin: None,
            restore_attempted: 0,
            restore_confirmed: 0,
            extensions: BTreeMap::new(),
        }
    }
    pub(crate) fn validate(&self, identity: &Identity) -> Result<()> {
        if self.schema != 1
            || &self.identity != identity
            || self.partner == 0
            || self.target == 0
            || !(1..=8).contains(&self.copies)
            || self.operations.len() > 256
            || self.states.is_empty()
            || self.states.len() > 1024
            || self.confirmed > self.attempted
            // A receipt is bounded to1024 states; reject before any usize addition.
            || self.attempted >= 1024
            || self.states.len() < self.attempted + 1
            || self.states.len()
                > self.attempted
                    + 1
                    + usize::from(
                        self.recovery_observation.as_deref()
                            == Some("missing_attempted_duplicate_slots"),
                    )
            || self.restore_confirmed > self.restore_attempted
            || self.restore_attempted > self.restore_operations.len()
        {
            return Err(Error::Receipt);
        }
        self.identity.validate()?;
        let mut state = self.before.layout().map_err(|_| Error::Receipt)?;
        if canonical(&state) != self.states[0] {
            return Err(Error::Receipt);
        }
        let selection = Selection {
            partner: self.partner,
            combination: self
                .combination
                .clone()
                .unwrap_or_else(|| vec![[self.target, self.copies]]),
            release: true,
        };
        selection.validate().map_err(|_| Error::Receipt)?;
        for operation in self.operations.iter().chain(self.restore_operations.iter()) {
            changed(&state, *operation).map_err(|_| Error::Receipt)?;
        }
        if matches!(self.status, Status::Pending | Status::Applied) {
            if self.attempted > self.operations.len() || self.attempted - self.confirmed > 3 {
                return Err(Error::Receipt);
            }
            for (index, operation) in self.operations.iter().take(self.attempted).enumerate() {
                state = changed(&state, *operation).map_err(|_| Error::Receipt)?;
                if canonical(&state) != self.states[index + 1] {
                    return Err(Error::Receipt);
                }
            }
        }
        if self.status == Status::Applied
            && (self.attempted != self.operations.len() || self.confirmed != self.attempted)
        {
            return Err(Error::Receipt);
        }
        Ok(())
    }
    pub(crate) fn blocks(&self) -> bool {
        matches!(self.status, Status::Pending | Status::Restoring)
    }
}

// Reject duplicate JSON object keys at every depth before deserializing schema 1.
struct Unique(Value);
impl<'de> Deserialize<'de> for Unique {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        struct Visit;
        impl<'de> serde::de::Visitor<'de> for Visit {
            type Value = Unique;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("unambiguous JSON")
            }
            fn visit_bool<E: serde::de::Error>(self, v: bool) -> std::result::Result<Unique, E> {
                Ok(Unique(Value::Bool(v)))
            }
            fn visit_i64<E: serde::de::Error>(self, v: i64) -> std::result::Result<Unique, E> {
                Ok(Unique(v.into()))
            }
            fn visit_u64<E: serde::de::Error>(self, v: u64) -> std::result::Result<Unique, E> {
                Ok(Unique(v.into()))
            }
            fn visit_f64<E: serde::de::Error>(self, v: f64) -> std::result::Result<Unique, E> {
                serde_json::Number::from_f64(v)
                    .map(|n| Unique(Value::Number(n)))
                    .ok_or_else(|| E::custom("invalid number"))
            }
            fn visit_str<E: serde::de::Error>(self, v: &str) -> std::result::Result<Unique, E> {
                Ok(Unique(Value::String(v.into())))
            }
            fn visit_string<E: serde::de::Error>(
                self,
                v: String,
            ) -> std::result::Result<Unique, E> {
                Ok(Unique(Value::String(v)))
            }
            fn visit_unit<E: serde::de::Error>(self) -> std::result::Result<Unique, E> {
                Ok(Unique(Value::Null))
            }
            fn visit_none<E: serde::de::Error>(self) -> std::result::Result<Unique, E> {
                Ok(Unique(Value::Null))
            }
            fn visit_seq<A: serde::de::SeqAccess<'de>>(
                self,
                mut a: A,
            ) -> std::result::Result<Unique, A::Error> {
                let mut rows = Vec::new();
                while let Some(Unique(v)) = a.next_element()? {
                    rows.push(v);
                }
                Ok(Unique(Value::Array(rows)))
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut a: A,
            ) -> std::result::Result<Unique, A::Error> {
                let mut rows = serde_json::Map::new();
                while let Some((key, Unique(v))) = a.next_entry::<String, Unique>()? {
                    if rows.insert(key, v).is_some() {
                        return Err(serde::de::Error::custom("duplicate key"));
                    }
                }
                Ok(Unique(Value::Object(rows)))
            }
        }
        d.deserialize_any(Visit)
    }
}
pub(crate) fn unique_value(raw:&[u8])->Result<Value> {
    if raw.len() as u64>MAX_RECEIPT{return Err(Error::Receipt);}
    let Unique(value)=serde_json::from_slice(raw).map_err(|_|Error::Receipt)?;Ok(value)
}
pub(crate) fn parse(raw: &[u8], identity: &Identity) -> Result<Receipt> {
    if raw.len() as u64 > MAX_RECEIPT {
        return Err(Error::Receipt);
    }
    let Unique(value) = serde_json::from_slice(raw).map_err(|_| Error::Receipt)?;
    let receipt: Receipt = serde_json::from_value(value).map_err(|_| Error::Receipt)?;
    receipt.validate(identity)?;
    Ok(receipt)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FileId(u64, u64);
pub(crate) fn file_id(file: &File) -> Result<FileId> {
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Storage::FileSystem::{
            GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION,
        };
        let mut info = std::mem::MaybeUninit::<BY_HANDLE_FILE_INFORMATION>::zeroed();
        if unsafe { GetFileInformationByHandle(file.as_raw_handle(), info.as_mut_ptr()) } == 0 {
            return Err(Error::Storage);
        }
        let info = unsafe { info.assume_init() };
        Ok(FileId(
            u64::from(info.dwVolumeSerialNumber),
            (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow),
        ))
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let m = file.metadata().map_err(|_| Error::Storage)?;
        Ok(FileId(m.dev(), m.ino()))
    }
    #[cfg(not(any(windows, unix)))]
    {
        let _ = file;
        Err(Error::Storage)
    }
}
pub(crate) fn open_directory(path: &Path) -> Result<File> {
    crate::accounts::no_redirect(path).map_err(|_| Error::Storage)?;
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        opts.custom_flags(0x02000000);
    }
    let file = opts.open(path).map_err(|_| Error::Storage)?;
    if !file.metadata().map_err(|_| Error::Storage)?.is_dir() {
        return Err(Error::Storage);
    }
    Ok(file)
}
pub(crate) fn replace(from: &Path, to: &Path) -> Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Storage::FileSystem::{
            MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH,
        };
        let from: Vec<u16> = from.as_os_str().encode_wide().chain(Some(0)).collect();
        let to: Vec<u16> = to.as_os_str().encode_wide().chain(Some(0)).collect();
        if unsafe {
            MoveFileExW(
                from.as_ptr(),
                to.as_ptr(),
                MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
            )
        } == 0
        {
            return Err(Error::Storage);
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        fs::rename(from, to).map_err(|_| Error::Storage)
    }
}
pub(crate) struct Store {
    root: PathBuf,
    identity: Identity,
    directory: File,
    directory_id: FileId,
    _lock: File,
    lock_id: FileId,
}
impl Store {
    pub(crate) fn acquire(root: &Path, identity: Identity) -> Result<Self> {
        identity.validate()?;
        if !root.is_absolute() {
            return Err(Error::Storage);
        }
        crate::accounts::no_redirect(root).map_err(|_| Error::Storage)?;
        fs::create_dir_all(root).map_err(|_| Error::Storage)?;
        // Original Python uses json.dumps([rid, server]) including the single space.
        let server = serde_json::to_string(&identity.1).map_err(|_| Error::Storage)?;
        let key = format!("[{}, {}]", identity.0, server);
        let folder = root.join(format!("{:x}", Sha256::digest(key.as_bytes())));
        crate::accounts::no_redirect(&folder).map_err(|_| Error::Storage)?;
        fs::create_dir_all(&folder).map_err(|_| Error::Storage)?;
        let directory = open_directory(&folder)?;
        let directory_id = file_id(&directory)?;
        let path = folder.join("operation.lock");
        crate::accounts::no_redirect(&path).map_err(|_| Error::Storage)?;
        let mut options = OpenOptions::new();
        options.read(true).write(true).create(true).truncate(false);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            // Match the legacy operation lock: retain read/write sharing while
            // denying rename/delete for the lifetime of this owned lock handle.
            options.share_mode(0x1 | 0x2);
        }
        let mut lock = options.open(&path).map_err(|_| Error::Storage)?;
        lock.try_lock_exclusive().map_err(|_| Error::Busy)?;
        if lock.metadata().map_err(|_| Error::Storage)?.len() == 0 {
            lock.write_all(&[0]).map_err(|_| Error::Storage)?;
            lock.sync_all().map_err(|_| Error::Storage)?;
        }
        let value = Self {
            root: folder,
            identity,
            directory,
            directory_id,
            lock_id: file_id(&lock)?,
            _lock: lock,
        };
        value.current()?;
        Ok(value)
    }
    pub(crate) fn current(&self) -> Result<()> {
        if file_id(&self.directory)? != self.directory_id
            || file_id(&open_directory(&self.root)?)? != self.directory_id
        {
            return Err(Error::Storage);
        }
        let path = self.root.join("operation.lock");
        crate::accounts::no_redirect(&path).map_err(|_| Error::Storage)?;
        let current = OpenOptions::new().read(true).write(true).open(&path)
            .map_err(|_| Error::Storage)?;
        if file_id(&self._lock)? != self.lock_id || file_id(&current)? != self.lock_id {
            return Err(Error::Storage);
        }
        crate::accounts::no_redirect(&path).map_err(|_| Error::Storage)?;
        Ok(())
    }
    fn path(&self, name: &str) -> Result<PathBuf> {
        self.current()?;
        if name.len() > 128
            || !name.ends_with(".json")
            || !name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.' || b == b'_')
        {
            return Err(Error::Receipt);
        }
        let path = self.root.join(name);
        crate::accounts::no_redirect(&path).map_err(|_| Error::Storage)?;
        Ok(path)
    }
    pub(crate) fn read(&self, name: &str) -> Result<Receipt> {
        let path = self.path(name)?;
        let mut f = File::open(&path).map_err(|_| Error::Storage)?;
        if !f.metadata().map_err(|_| Error::Storage)?.is_file() {
            return Err(Error::Storage);
        }
        let mut raw = Vec::new();
        Read::by_ref(&mut f)
            .take(MAX_RECEIPT + 1)
            .read_to_end(&mut raw)
            .map_err(|_| Error::Storage)?;
        self.current()?;
        parse(&raw, &self.identity)
    }
    pub(crate) fn all(&self) -> Result<Vec<(String, Receipt)>> {
        self.current()?;
        let mut files = Vec::new();
        for row in fs::read_dir(&self.root).map_err(|_| Error::Storage)? {
            let row = row.map_err(|_| Error::Storage)?;
            let name = row.file_name().into_string().map_err(|_| Error::Storage)?;
            if name.ends_with(".json") {
                files.push(name);
            }
        }
        if files.len() > 10000 {
            return Err(Error::Receipt);
        }
        files.sort();
        files
            .into_iter()
            .map(|name| {
                let value = self.read(&name)?;
                Ok((name, value))
            })
            .collect()
    }
    pub(crate) fn save(&self, name: &str, receipt: &Receipt) -> Result<()> {
        receipt.validate(&self.identity)?;
        let path = self.path(name)?;
        let temporary = self.root.join(format!(".{}.tmp", uuid::Uuid::new_v4()));
        let raw = serde_json::to_vec_pretty(receipt).map_err(|_| Error::Receipt)?;
        if raw.len() as u64 > MAX_RECEIPT {
            return Err(Error::Receipt);
        }
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)
            .map_err(|_| Error::Storage)?;
        let result = (|| {
            file.write_all(&raw).map_err(|_| Error::Storage)?;
            file.sync_all().map_err(|_| Error::Storage)?;
            drop(file);
            self.current()?;
            crate::accounts::no_redirect(&path).map_err(|_| Error::Storage)?;
            replace(&temporary, &path)?;
            self.current()?;
            #[cfg(unix)]
            self.directory.sync_all().map_err(|_| Error::Storage)?;
            let stored = self.read(name)?;
            if serde_json::to_value(&stored).ok() != serde_json::to_value(receipt).ok() {
                return Err(Error::Storage);
            }
            Ok(())
        })();
        if result.is_err() {
            let _ = fs::remove_file(temporary);
        }
        result
    }
    pub(crate) fn fresh_name(&self) -> Result<String> {
        self.current()?;
        Ok(format!(
            "{}-{}.json",
            chrono::Local::now().format("%Y%m%d-%H%M%S-%6f"),
            &uuid::Uuid::new_v4().simple().to_string()[..8]
        ))
    }
}
