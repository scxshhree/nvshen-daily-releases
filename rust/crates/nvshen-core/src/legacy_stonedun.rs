//! Read-only custody of original paid star-dungeon receipts, never send authority.
use super::{check, Projection};
use fs2::FileExt;
use serde::{
    de::{self, DeserializeSeed, MapAccess, SeqAccess, Visitor},
    Deserialize, Deserializer,
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fmt::Write,
    fs::{self, File, OpenOptions},
    io::Read,
    path::{Path, PathBuf},
    time::SystemTime,
};

type Result<T> = std::result::Result<T, String>;
#[path = "stonedun_caretaker_import.rs"]
pub(crate) mod caretaker_import;
const RECEIPT_DIRECTORY: &str = "stonedun_paid_receipts";
const MAX_RECEIPT: u64 = 16 * 1024 * 1024;
const MAX_SETTINGS: u64 = 4 * 1024 * 1024;
const MAX_CARETAKER: u64 = 512 * 1024 * 1024;
const IMPORT_FILES: &[&str] = &[
    "task_params.json",
    "gui_state.json",
    "unattended_settings.json",
    "daily_presets.json",
    "task_param_presets.json",
];

fn error() -> String {
    "Original star-dungeon records are invalid, changed or unresolved; no record was reset".into()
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
    // The owned handle remains valid while the API fills this structure.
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
    Err("Original star-dungeon file custody is unsupported on this platform".into())
}

struct Directory {
    path: PathBuf,
    held: File,
    identity: (u64, u64),
}

impl Directory {
    fn open(path: &Path) -> Result<File> {
        path_check(path)?;
        let mut options = OpenOptions::new();
        options.read(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            options.custom_flags(0x02000000);
        }
        let file = options.open(path).map_err(|_| error())?;
        if !file.metadata().map_err(|_| error())?.is_dir() {
            return Err(error());
        }
        path_check(path)?;
        Ok(file)
    }

    fn capture(path: &Path) -> Result<Self> {
        let held = Self::open(path)?;
        let fact = Self {
            path: path.into(),
            identity: file_id(&held)?,
            held,
        };
        fact.recheck()?;
        Ok(fact)
    }

    fn recheck(&self) -> Result<()> {
        let current = Self::open(&self.path)?;
        if file_id(&self.held)? != self.identity || file_id(&current)? != self.identity {
            return Err(error());
        }
        Ok(())
    }
}

fn optional_directory(path: &Path) -> Result<Option<Directory>> {
    path_check(path)?;
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_dir() => Directory::capture(path).map(Some),
        Err(cause) if cause.kind() == std::io::ErrorKind::NotFound => Ok(None),
        _ => Err(error()),
    }
}

fn require_absent(path: &Path) -> Result<()> {
    path_check(path)?;
    match fs::symlink_metadata(path) {
        Err(cause) if cause.kind() == std::io::ErrorKind::NotFound => Ok(()),
        _ => Err(error()),
    }
}

struct SourceFile {
    path: PathBuf,
    held: File,
    identity: (u64, u64),
    stamp: (u64, SystemTime),
    hash: String,
}

impl SourceFile {
    fn capture(path: &Path, maximum: u64) -> Result<Option<(Self, Vec<u8>)>> {
        path_check(path)?;
        let mut held = match File::open(path) {
            Ok(file) => file,
            Err(cause) if cause.kind() == std::io::ErrorKind::NotFound => {
                require_absent(path)?;
                return Ok(None);
            }
            Err(_) => return Err(error()),
        };
        let metadata = held.metadata().map_err(|_| error())?;
        if !metadata.is_file() || metadata.len() > maximum {
            return Err(error());
        }
        let identity = file_id(&held)?;
        let stamp = (metadata.len(), metadata.modified().map_err(|_| error())?);
        let mut raw = Vec::new();
        (&mut held)
            .take(maximum + 1)
            .read_to_end(&mut raw)
            .map_err(|_| error())?;
        if raw.len() as u64 != stamp.0 || raw.len() as u64 > maximum {
            return Err(error());
        }
        let fact = Self {
            path: path.into(),
            held,
            identity,
            stamp,
            hash: format!("{:x}", Sha256::digest(&raw)),
        };
        fact.recheck()?;
        Ok(Some((fact, raw)))
    }

    fn recheck(&self) -> Result<()> {
        path_check(&self.path)?;
        let mut current = File::open(&self.path).map_err(|_| error())?;
        let metadata = current.metadata().map_err(|_| error())?;
        if !metadata.is_file()
            || file_id(&self.held)? != self.identity
            || file_id(&current)? != self.identity
            || (metadata.len(), metadata.modified().map_err(|_| error())?) != self.stamp
        {
            return Err(error());
        }
        let mut hash = Sha256::new();
        let mut length = 0_u64;
        let mut buffer = [0_u8; 65536];
        loop {
            let count = current.read(&mut buffer).map_err(|_| error())?;
            if count == 0 {
                break;
            }
            length = length.checked_add(count as u64).ok_or_else(error)?;
            if length > self.stamp.0 {
                return Err(error());
            }
            hash.update(&buffer[..count]);
        }
        let after = current.metadata().map_err(|_| error())?;
        if length != self.stamp.0
            || format!("{:x}", hash.finalize()) != self.hash
            || file_id(&current)? != self.identity
            || (after.len(), after.modified().map_err(|_| error())?) != self.stamp
        {
            return Err(error());
        }
        path_check(&self.path)?;
        let named = File::open(&self.path).map_err(|_| error())?;
        if file_id(&named)? != self.identity {
            return Err(error());
        }
        Ok(())
    }
}

fn recheck_optional(path: &Path, source: Option<&SourceFile>) -> Result<()> {
    match source {
        Some(source) => source.recheck(),
        None => require_absent(path),
    }
}

struct StrictValue(Value);

impl<'de> Deserialize<'de> for StrictValue {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        struct StrictVisitor;
        impl<'de> Visitor<'de> for StrictVisitor {
            type Value = StrictValue;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("finite JSON without duplicate object keys")
            }
            fn visit_bool<E: de::Error>(self, value: bool) -> std::result::Result<Self::Value, E> {
                Ok(StrictValue(value.into()))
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
                Ok(StrictValue(value.into()))
            }
            fn visit_string<E: de::Error>(self, value: String) -> std::result::Result<Self::Value, E> {
                Ok(StrictValue(value.into()))
            }
            fn visit_none<E: de::Error>(self) -> std::result::Result<Self::Value, E> {
                Ok(StrictValue(Value::Null))
            }
            fn visit_unit<E: de::Error>(self) -> std::result::Result<Self::Value, E> {
                Ok(StrictValue(Value::Null))
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> std::result::Result<Self::Value, A::Error> {
                let mut values = Vec::new();
                while let Some(value) = seq.next_element::<StrictValue>()? {
                    if values.len() >= 100000 {
                        return Err(de::Error::custom("JSON collection limit"));
                    }
                    values.push(value.0);
                }
                Ok(StrictValue(Value::Array(values)))
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> std::result::Result<Self::Value, A::Error> {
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

fn strict_json(raw: &[u8], bom: bool) -> Result<Value> {
    let raw = if bom { raw.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(raw) } else { raw };
    let mut deserializer = serde_json::Deserializer::from_slice(raw);
    let value = StrictValue::deserialize(&mut deserializer).map_err(|_| error())?.0;
    deserializer.end().map_err(|_| error())?;
    Ok(value)
}

fn python_role_json(rid: u32, server: &str) -> Result<String> {
    if rid == 0 || server.is_empty() || server.len() > 4096 || server.contains('\0') {
        return Err(error());
    }
    let encoded = serde_json::to_string(server).map_err(|_| error())?;
    let mut ascii = String::new();
    for character in encoded.chars() {
        if character.is_ascii() && character != '\u{7f}' {
            ascii.push(character);
        } else {
            for unit in character.encode_utf16(&mut [0; 2]) {
                write!(ascii, "\\u{unit:04x}").map_err(|_| error())?;
            }
        }
    }
    Ok(format!("[{rid}, {ascii}]"))
}

pub(crate) fn receipt_key(rid: u32, server: &str) -> Result<String> {
    Ok(format!("{:x}", Sha256::digest(python_role_json(rid, server)?.as_bytes())))
}

fn unsigned(value: &Value, maximum: u64) -> Result<u64> {
    value.as_u64().filter(|value| *value <= maximum).ok_or_else(error)
}

fn validate_state(value: &Value) -> Result<()> {
    let rows = value.get("list").and_then(Value::as_array).ok_or_else(error)?;
    let passed = value.get("pass_list").and_then(Value::as_array).ok_or_else(error)?;
    if rows.len() > 6 || passed.len() > 54 {
        return Err(error());
    }
    let mut previous = 0;
    for row in rows {
        let kind = unsigned(&row["type"], 6)?;
        unsigned(&row["day_num"], 9)?;
        if kind == 0 || kind <= previous {
            return Err(error());
        }
        previous = kind;
    }
    let mut previous = 0;
    for row in passed {
        let stage = unsigned(&row["id"], u64::from(u32::MAX))?;
        if stage <= previous || !(1..=6).contains(&(stage / 100)) || !(1..=9).contains(&(stage % 100)) {
            return Err(error());
        }
        previous = stage;
    }
    Ok(())
}

fn validate_confirmed(value: &Value) -> Result<()> {
    value.as_object().ok_or_else(error)?;
    unsigned(&value["day"], i64::MAX as u64)?;
    let target = unsigned(&value["target"], 609)?;
    if !(601..=609).contains(&target) || unsigned(&value["cost"], 100)? != 100 {
        return Err(error());
    }
    let before = value.get("before").ok_or_else(error)?;
    let after = value.get("after").ok_or_else(error)?;
    validate_state(before)?;
    validate_state(after)?;
    if !before["pass_list"].as_array().ok_or_else(error)?.iter().any(|row| row["id"].as_u64() == Some(target)) {
        return Err(error());
    }
    let mut expected = before.clone();
    let rows = expected["list"].as_array_mut().ok_or_else(error)?;
    let row = rows.iter_mut().find(|row| row["type"].as_u64() == Some(6)).ok_or_else(error)?;
    let used = unsigned(&row["day_num"], 8)?;
    if used < 2 {
        return Err(error());
    }
    row["day_num"] = (used + 1).into();
    if expected != *after {
        return Err(error());
    }
    Ok(())
}

fn validate_receipt(raw: &[u8], rid: u32, server: &str) -> Result<usize> {
    validate_receipt_for_day(raw,rid,server,None)
}

fn prior_charge(pending:&Value,folder:&Path,identity:&str,day:i64)->Result<()>{
    let prior=pending["day"].as_i64().filter(|d| *d>0 && *d<day).ok_or_else(error)?;
    let target=unsigned(&pending["target"],609)?;
    if !(601..=609).contains(&target) || pending["cost"]!=100 || pending["gold"].as_u64().is_none_or(|g|g<100)
        || pending.as_object().is_none_or(|o|o.len()!=5) {return Err(error());}
    let before=&pending["before"];
    validate_state(before)?;
    if !before["pass_list"].as_array().is_some_and(|rows|rows.iter().any(|r|r["id"]==target))
        || !before["list"].as_array().is_some_and(|rows|rows.iter().any(|r|r["type"]==6 &&
            r["day_num"].as_u64().is_some_and(|n|(2..=8).contains(&n)))) {return Err(error());}
    let path=folder.join("diamond_spending.sqlite3");
    path_check(&path)?;
    let mut db=rusqlite::Connection::open_with_flags(&path,rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(|_|error())?;
    let tx=db.transaction().map_err(|_|error())?;
    let archived=crate::economic::labyrinth::archived_debits(&tx,identity,day).map_err(|_|error())?;
    let mut statement=tx.prepare("SELECT id,state FROM entries WHERE identity=? AND day=? AND category='stargod'
        AND reserved=100 AND state IN ('accounted','pending')").map_err(|_|error())?;
    let rows=statement.query_map(rusqlite::params![identity,prior],|r| Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?)))
        .map_err(|_|error())?.collect::<std::result::Result<Vec<_>,_>>().map_err(|_|error())?;
    if rows.len()!=1 || rows[0].1!="accounted" || !archived.contains(&rows[0].0) {return Err(error());}
    Ok(())
}

fn validate_receipt_for_day(raw:&[u8],rid:u32,server:&str,scope:Option<(&Path,&str,i64)>)->Result<usize>{
    let value = strict_json(raw, false)?;
    value.as_object().ok_or_else(error)?;
    if value["schema"].as_u64() != Some(1)
        || value["role"] != json!([rid, server])
        || value.get("pending").is_none()
    {
        return Err(error());
    }
    if !value["pending"].is_null() {
        let (folder,identity,day)=scope.ok_or_else(error)?;
        prior_charge(&value["pending"],folder,identity,day)?;
    }
    let confirmed = value["confirmed"].as_array().ok_or_else(error)?;
    if confirmed.len() > 32768 {
        return Err(error());
    }
    for row in confirmed {
        validate_confirmed(row)?;
    }
    Ok(confirmed.len())
}

/// Retains the importer's actual protected legacySource; it cannot be made from a path.
struct ImportedSource {
    protected: crate::settings::stonedun_legacy_owner::ImportedSettings,
    folder: Directory,
    files: BTreeMap<String, Option<SourceFile>>,
}

impl ImportedSource {
    fn capture(store: &crate::settings::Store, revision: &str) -> Result<Self> {
        let protected = store.original_stonedun_import(revision)?;
        let source = protected.source().to_owned();
        path_check(&source)?;
        if !source.is_absolute() || source.canonicalize().map_err(|_| error())? != source {
            return Err(error());
        }
        let folder = Directory::capture(&source)?;
        let mut files = BTreeMap::new();
        let mut any = false;
        for name in IMPORT_FILES {
            let captured = SourceFile::capture(&source.join(name), MAX_SETTINGS)?;
            let fact = match captured {
                Some((fact, raw)) => {
                    if !strict_json(&raw, true)?.is_object() {
                        return Err(error());
                    }
                    any = true;
                    Some(fact)
                }
                None => None,
            };
            files.insert((*name).into(), fact);
        }
        if !any {
            return Err("The original imported settings files are unavailable".into());
        }
        let proof = Self { protected, folder, files };
        proof.recheck()?;
        Ok(proof)
    }

    fn recheck(&self) -> Result<()> {
        self.protected.recheck()?;
        if self.protected.source() != self.folder.path
        {
            return Err(error());
        }
        self.folder.recheck()?;
        for (name, original) in &self.files {
            recheck_optional(&self.folder.path.join(name), original.as_ref())?;
        }
        Ok(())
    }
}

pub(crate) struct StonedunGuard {
    source: ImportedSource,
    identity: String,
    rid: u32,
    server: String,
    caretaker: Option<SourceFile>,
    caretaker_lock: Option<SourceFile>,
    receipt_folder: Option<Directory>,
    receipt_path: PathBuf,
    receipt: Option<SourceFile>,
    #[cfg(test)]
    confirmed_count: usize,
}

impl StonedunGuard {
    /// Capture current original files only; absent files are observations, not success.
    pub(crate) fn capture(
        store: &crate::settings::Store,
        revision: &str,
        identity: &str,
        rid: u32,
        server: &str,
    ) -> Result<Self> {
        Self::capture_for_day(store,revision,identity,rid,server,None)
    }
    pub(crate) fn capture_for_day(store:&crate::settings::Store,revision:&str,identity:&str,
        rid:u32,server:&str,day:Option<i64>)->Result<Self>{
        if identity.len() != 64 || !identity.bytes().all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)) {
            return Err(error());
        }
        let key = receipt_key(rid, server)?;
        let source = ImportedSource::capture(store, revision)?;
        let folder = &source.folder.path;
        let caretaker_lock = match SourceFile::capture(&folder.join("unattended.lock"), 4096)? {
            Some((file, _)) => {
                FileExt::try_lock_shared(&file.held).map_err(|_| error())?;
                Some(file)
            }
            None => None,
        };
        let caretaker = match SourceFile::capture(&folder.join("unattended.json"), MAX_CARETAKER)? {
            Some((file, raw)) => {
                let raw = raw.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&raw);
                let mut deserializer = serde_json::Deserializer::from_slice(raw);
                let projection = Projection { identity, part: 0 }.deserialize(&mut deserializer).map_err(|_| error())?;
                deserializer.end().map_err(|_| error())?;
                check(&projection, identity, "stonedun")?;
                Some(file)
            }
            None => None,
        };
        let directory = folder.join(RECEIPT_DIRECTORY);
        let receipt_folder = optional_directory(&directory)?;
        let receipt_path = directory.join(format!("{key}.json"));
        require_absent(&receipt_path.with_extension("lock"))?;
        let (receipt, confirmed_count) = match SourceFile::capture(&receipt_path, MAX_RECEIPT)? {
            Some((file, raw)) => (Some(file), match day {
                Some(day)=>validate_receipt_for_day(&raw,rid,server,Some((folder,identity,day)))?,
                None=>validate_receipt(&raw,rid,server)?,
            }),
            None => (None, 0),
        };
        #[cfg(not(test))]
        let _ = confirmed_count;
        let guard = Self {
            source, identity: identity.into(), rid, server: server.into(), caretaker,
            caretaker_lock, receipt_folder, receipt_path, receipt,
            #[cfg(test)]
            confirmed_count,
        };
        guard.recheck(identity, rid, server)?;
        Ok(guard)
    }

    /// Revalidate custody, including continued absence; this is not action admission.
    pub(crate) fn recheck(&self, identity: &str, rid: u32, server: &str) -> Result<()> {
        if self.identity != identity || self.rid != rid || self.server != server {
            return Err(error());
        }
        self.source.recheck()?;
        let folder = &self.source.folder.path;
        recheck_optional(&folder.join("unattended.lock"), self.caretaker_lock.as_ref())?;
        recheck_optional(&folder.join("unattended.json"), self.caretaker.as_ref())?;
        match &self.receipt_folder {
            Some(original) => original.recheck()?,
            None => require_absent(&folder.join(RECEIPT_DIRECTORY))?,
        }
        require_absent(&self.receipt_path.with_extension("lock"))?;
        recheck_optional(&self.receipt_path, self.receipt.as_ref())?;
        Ok(())
    }

    /// Root must also compose current source/account ownership and durable attempt custody.
    pub(crate) fn check_new_work(&self, identity: &str, rid: u32, server: &str) -> Result<()> {
        self.recheck(identity, rid, server)?;
        if self.receipt.is_none() {
            return Err(
                "Original star-dungeon receipt absence lacks importer provenance; no record was synthesized"
                    .into(),
            );
        }
        Ok(())
    }

    pub(crate) fn check_imported_absence(
        &self,
        proof: &crate::settings::stonedun::AbsenceProof<'_>,
        identity: &str,
        rid: u32,
        server: &str,
    ) -> Result<()> {
        self.recheck(identity, rid, server)?;
        if self.receipt.is_some() {
            return Err(error());
        }
        proof.check_legacy(self.source(), identity, rid, server)?;
        self.recheck(identity, rid, server)
    }

    pub(crate) fn source(&self) -> &Path {
        &self.source.folder.path
    }

    #[cfg(test)]
    pub(crate) fn evidence(&self) -> Value {
        json!({
            "kind":"legacy-stonedun-readonly-fence",
            "role":{"rid":self.rid,"server":self.server},
            "settingsRevision":self.source.protected.revision(),
            "receiptKey":self.receipt_path.file_stem().and_then(|name|name.to_str()),
            "receiptRootPresent":self.receipt_folder.is_some(),
            "receiptPresent":self.receipt.is_some(),
            "receiptSha256":self.receipt.as_ref().map(|file| &file.hash),
            "confirmedCount":self.confirmed_count,
            "caretakerSha256":self.caretaker.as_ref().map(|file| &file.hash),
            "sourceHashes":self.source.files.iter().map(|(name, file)| {
                (name.clone(), file.as_ref().map(|file| file.hash.clone()))
            }).collect::<BTreeMap<_, _>>(),
            "importTimeReceiptAbsenceProven":false,
            "custodyOnly":true,
            "nativeAuthority":false,
            "settlesOldPending":false
        })
    }
}

#[cfg(all(test, any(windows, unix)))]
#[path = "legacy_stonedun_tests.rs"]
mod tests;
