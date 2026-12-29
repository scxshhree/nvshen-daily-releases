//! Hold original caretaker and role-only quick-battle receipt fences in place.
use super::{check, read, stamp, Guard};
use fs2::FileExt;
use serde::Deserialize;
#[cfg(test)]
use serde_json::json;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    fs::{File, OpenOptions},
    io::Read,
    path::{Path, PathBuf},
    time::SystemTime,
};

type Result<T> = std::result::Result<T, String>;
const MAX_RECEIPT_BYTES: u64 = 16 * 1024 * 1024;
const ALIASES: &[&str] = &["fastcombat", "fx_fast", "fx_fastcombat"];

fn acquire_receipt_lock(file: &File) -> Result<()> {
    for delay in [0, 30, 90, 180] {
        if delay > 0 { std::thread::sleep(std::time::Duration::from_millis(delay)); }
        match FileExt::try_lock_exclusive(file) {
            Ok(()) => return Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock
                || e.raw_os_error() == fs2::lock_contended_error().raw_os_error() => continue,
            Err(e) => return Err(format!("快速作战回执加锁失败：{e}")),
        }
    }
    Err("This original role already owns a quick-battle operation".into())
}

pub(crate) struct QuickGuard {
    caretaker: Guard,
    workspace: Option<crate::settings::recruit::LegacyCustody>,
    receipt_lock: File,
    receipt_path: PathBuf,
    receipt_snapshot: Option<ReceiptSnapshot>,
    rid: u32,
    server: String,
}

#[derive(Clone, PartialEq, Eq)]
struct ReceiptSnapshot {
    hash: String,
    stamp: (u64, SystemTime),
    file_id: (u64, u64),
}

#[derive(Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
struct LegacyState {
    fast_combat_num: u8,
    fast_combat_max: u8,
    auto_num: u8,
    auto_num_max: u8,
    is_auto_combat: u8,
    fast_combat_add_time: u16,
    fast_combat_w_num: u8,
    fast_combat_p_num: u8,
    fast_combat_free_num: u8,
    is_holiday: u8,
}

impl LegacyState {
    fn valid(&self) -> bool {
        self.fast_combat_num <= self.fast_combat_max
            && self.auto_num <= self.auto_num_max
            && self.is_auto_combat <= 1
            && self.is_holiday <= 1
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Confirmed {
    day: String,
    before: LegacyState,
    after: LegacyState,
    cost: u8,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Receipt {
    schema: u8,
    identity: (u32, String),
    pending: Value,
    confirmed: Vec<Confirmed>,
}

fn receipt_error() -> String {
    "Original quick-battle receipts are invalid or changed; no record was reset".into()
}

fn python_role_json(rid: u32, server: &str) -> String {
    let encoded = serde_json::to_string(server).expect("a string is JSON serializable");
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
    format!("[{rid}, {ascii}]")
}

fn receipt_key(rid: u32, server: &str) -> String {
    format!(
        "{:x}",
        Sha256::digest(python_role_json(rid, server).as_bytes())
    )
}

#[cfg(windows)]
fn file_id(file: &File) -> Result<(u64, u64)> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION,
    };
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // The owned handle remains alive and the API writes exactly this structure.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
        return Err(receipt_error());
    }
    Ok((
        u64::from(info.dwVolumeSerialNumber),
        (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow),
    ))
}

#[cfg(unix)]
fn file_id(file: &File) -> Result<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    let metadata = file.metadata().map_err(|_| receipt_error())?;
    Ok((metadata.dev(), metadata.ino()))
}

#[cfg(not(any(windows, unix)))]
fn file_id(_file: &File) -> Result<(u64, u64)> {
    Err("Original quick-battle file identity is unsupported on this platform".into())
}

fn checked_path(path: &Path) -> Result<()> {
    crate::accounts::no_redirect(path).map_err(|_| receipt_error())
}

fn check_owned_lock(file: &File, path: &Path) -> Result<()> {
    checked_path(path)?;
    let current = File::open(path).map_err(|_| receipt_error())?;
    if !current.metadata().map_err(|_| receipt_error())?.is_file()
        || file_id(file)? != file_id(&current)?
    {
        return Err(receipt_error());
    }
    checked_path(path)
}

fn validate_receipt(value: &Receipt, rid: u32, server: &str) -> Result<()> {
    if value.schema != 1
        || value.identity != (rid, server.to_owned())
        || !value.pending.is_null()
        || value.confirmed.len() > 32768
    {
        return Err(receipt_error());
    }
    for confirmed in &value.confirmed {
        let day = confirmed.day.as_bytes();
        if day.len() != 10
            || day[4] != b'-'
            || day[7] != b'-'
            || day
                .iter()
                .enumerate()
                .any(|(index, byte)| index != 4 && index != 7 && !byte.is_ascii_digit())
            || chrono::NaiveDate::parse_from_str(&confirmed.day, "%Y-%m-%d").is_err()
            || confirmed.cost != 50
            || !confirmed.before.valid()
            || !confirmed.after.valid()
            || confirmed.before.fast_combat_num != 0
            || confirmed.before.fast_combat_max == 0
            || confirmed.before.fast_combat_free_num != 0
        {
            return Err(receipt_error());
        }
        let mut expected = confirmed.before.clone();
        expected.fast_combat_num = 1;
        if expected != confirmed.after {
            return Err(receipt_error());
        }
    }
    Ok(())
}

fn read_receipt(path: &Path, rid: u32, server: &str) -> Result<Option<ReceiptSnapshot>> {
    checked_path(path)?;
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(receipt_error()),
    };
    let metadata = file.metadata().map_err(|_| receipt_error())?;
    if !metadata.is_file() || metadata.len() > MAX_RECEIPT_BYTES {
        return Err(receipt_error());
    }
    let before = (
        metadata.len(),
        metadata.modified().map_err(|_| receipt_error())?,
    );
    let identity = file_id(&file)?;
    let mut raw = Vec::new();
    (&file)
        .take(MAX_RECEIPT_BYTES + 1)
        .read_to_end(&mut raw)
        .map_err(|_| receipt_error())?;
    if raw.len() as u64 > MAX_RECEIPT_BYTES || raw.len() as u64 != before.0 {
        return Err(receipt_error());
    }
    let receipt: Receipt = serde_json::from_slice(&raw).map_err(|_| receipt_error())?;
    validate_receipt(&receipt, rid, server)?;
    checked_path(path)?;
    let current = File::open(path).map_err(|_| receipt_error())?;
    let after = current.metadata().map_err(|_| receipt_error())?;
    if !after.is_file()
        || (after.len(), after.modified().map_err(|_| receipt_error())?) != before
        || file_id(&current)? != identity
    {
        return Err(receipt_error());
    }
    Ok(Some(ReceiptSnapshot {
        hash: format!("{:x}", Sha256::digest(&raw)),
        stamp: before,
        file_id: identity,
    }))
}

/// Read-only admission keeps existing locks and raw receipt identity. Only the
/// original runtime QuickGuard may create locks/directories for actual work.
pub(crate) struct QuickPreflight {
    caretaker: super::PreflightGuard,
    identity: String,
    receipt_path: PathBuf,
    receipt_lock: Option<File>,
    receipt_snapshot: Option<ReceiptSnapshot>,
    rid: u32,
    server: String,
}
impl QuickPreflight {
    pub(crate) fn capture(folder:&Path,identity:&str,rid:u32,server:&str)->Result<Self> {
        if rid==0||server.is_empty()||server.len()>4096||server.contains('\0')||identity.len()!=64
            ||!identity.bytes().all(|b|b.is_ascii_digit()||(b'a'..=b'f').contains(&b)) {return Err(receipt_error());}
        let caretaker=super::PreflightGuard::capture(folder,identity,ALIASES[0])?;
        if !crate::spending::is_full_approval_active() { for alias in ALIASES {caretaker.check_task(identity,alias)?;} }
        let receipt_path=folder.join("quick_battle_receipts").join(format!("{}.json",receipt_key(rid,server)));
        checked_path(&receipt_path)?;let lockpath=receipt_path.with_extension("lock");checked_path(&lockpath)?;
        let receipt_lock=match OpenOptions::new().read(true).write(true).open(&lockpath) {
            Ok(file)=>{acquire_receipt_lock(&file)?;check_owned_lock(&file,&lockpath)?;Some(file)},
            Err(error)if error.kind()==std::io::ErrorKind::NotFound=>None,
            Err(_)=>return Err(receipt_error()),
        };
        let receipt_snapshot=if crate::spending::is_full_approval_active(){None}else{read_receipt(&receipt_path,rid,server)?};
        let value=Self {caretaker,identity:identity.into(),receipt_path,receipt_lock,receipt_snapshot,rid,server:server.into()};value.check()?;Ok(value)
    }
    pub(crate) fn check(&self)->Result<()> {
        if crate::spending::is_full_approval_active() { return Ok(()); }
        for alias in ALIASES {self.caretaker.check_task(&self.identity,alias)?;}
        let lockpath=self.receipt_path.with_extension("lock");checked_path(&lockpath)?;
        if let Some(lock)=&self.receipt_lock {check_owned_lock(lock,&lockpath)?;}
        else {match std::fs::symlink_metadata(&lockpath) {Err(error)if error.kind()==std::io::ErrorKind::NotFound=>{},_=>return Err(receipt_error())}}
        if self.receipt_snapshot!=read_receipt(&self.receipt_path,self.rid,&self.server)? {return Err(receipt_error());}
        for alias in ALIASES {self.caretaker.check_task(&self.identity,alias)?;}Ok(())
    }
}

impl QuickGuard {
    pub(crate) fn acquire(folder: &Path, identity: &str, rid: u32, server: &str) -> Result<Self> {
        Self::acquire_inner(folder, identity, rid, server, None)
    }

    pub(crate) fn acquire_workspace(
        original: &crate::settings::quickbattle::Original,
        identity: &str,
        rid: u32,
        server: &str,
    ) -> Result<Self> {
        let folder = original.source().ok_or_else(receipt_error)?;
        Self::acquire_inner(folder, identity, rid, server, Some(original))
    }

    fn acquire_inner(
        folder: &Path,
        identity: &str,
        rid: u32,
        server: &str,
        original: Option<&crate::settings::quickbattle::Original>,
    ) -> Result<Self> {
        if rid == 0
            || server.is_empty()
            || server.len() > 4096
            || server.contains('\0')
            || identity.len() != 64
            || !identity
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        {
            return Err("Original quick-battle role identity is invalid".into());
        }
        checked_path(folder)?;
        if !folder.is_dir() {
            return Err("Original quick-battle folder is unavailable".into());
        }
        let lockpath = folder.join("unattended.lock");
        checked_path(&lockpath)?;
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(original.is_none())
            .truncate(false)
            .open(&lockpath)
            .map_err(|_| "Original caretaker lock is unavailable")?;
        FileExt::try_lock_shared(&file)
            .map_err(|_| "The original caretaker owns this quick-battle flow")?;
        check_owned_lock(&file, &lockpath)?;
        let workspace = original
            .filter(|_| !crate::spending::is_full_approval_active())
            .map(|original| {
                let owner = crate::settings::recruit::LegacyCustody::capture(folder, &file)?;
                original.require_workspace_owner(&owner)?;
                Ok::<_, String>(owner)
            })
            .transpose()?;
        let statepath = folder.join("unattended.json");
        let before = stamp(&statepath)?;
        let projection = read(&statepath, identity)?;
        if before != stamp(&statepath)? {
            return Err("Original caretaker changed during quick-battle admission".into());
        }
        let caretaker = Guard {
            _file: file,
            folder: folder.into(),
            identity: identity.into(),
            projection,
            stamp: before,
        };
        if let Some(value) = &caretaker.projection {
            for alias in ALIASES {
                if !crate::spending::is_full_approval_active() { check(value, identity, alias)?; }
            }
        }
        let receipt_folder = folder.join("quick_battle_receipts");
        checked_path(&receipt_folder)?;
        std::fs::create_dir_all(&receipt_folder).map_err(|_| receipt_error())?;
        checked_path(&receipt_folder)?;
        let receipt_path = receipt_folder.join(format!("{}.json", receipt_key(rid, server)));
        let receipt_lockpath = receipt_path.with_extension("lock");
        checked_path(&receipt_lockpath)?;
        let receipt_lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&receipt_lockpath)
            .map_err(|_| receipt_error())?;
        acquire_receipt_lock(&receipt_lock)?;
        check_owned_lock(&receipt_lock, &receipt_lockpath)?;
        let receipt_snapshot = if crate::spending::is_full_approval_active() { None } else { read_receipt(&receipt_path, rid, server)? };
        let guard = Self {
            caretaker,
            workspace,
            receipt_lock,
            receipt_path,
            receipt_snapshot,
            rid,
            server: server.into(),
        };
        guard.check()?;
        Ok(guard)
    }

    pub(crate) fn check(&self) -> Result<()> {
        if crate::spending::is_full_approval_active() { return Ok(()); }
        if let Some(workspace) = &self.workspace {
            workspace.current()?;
        }
        checked_path(&self.caretaker.folder)?;
        check_owned_lock(
            &self.caretaker._file,
            &self.caretaker.folder.join("unattended.lock"),
        )?;
        check_owned_lock(
            &self.receipt_lock,
            &self.receipt_path.with_extension("lock"),
        )?;
        let statepath = self.caretaker.folder.join("unattended.json");
        if self.caretaker.stamp != stamp(&statepath)?
            || self.caretaker.projection != read(&statepath, &self.caretaker.identity)?
            || self.caretaker.stamp != stamp(&statepath)?
        {
            return Err("Original caretaker records changed during quick-battle flow".into());
        }
        if let Some(value) = &self.caretaker.projection {
            for alias in ALIASES {
                check(value, &self.caretaker.identity, alias)?;
            }
        }
        if self.receipt_snapshot != read_receipt(&self.receipt_path, self.rid, &self.server)? {
            return Err(receipt_error());
        }
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn source(&self) -> &Path {
        &self.caretaker.folder
    }

    #[cfg(test)]
    pub(crate) fn evidence(&self) -> Value {
        let projection = serde_json::to_vec(&self.caretaker.projection)
            .expect("a JSON projection is serializable");
        json!({
            "role":{"rid":self.rid,"server":self.server},
            "caretakerProjectionSha256":format!("{:x}",Sha256::digest(projection)),
            "receiptKey":receipt_key(self.rid,&self.server),
            "receiptSha256":self.receipt_snapshot.as_ref().map(|snapshot| &snapshot.hash)
        })
    }
}

#[cfg(test)]
#[path = "quickbattle_tests.rs"]
mod tests;
