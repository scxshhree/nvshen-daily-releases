//! Keep the original idle receipt and existence lock authoritative across both clients.
use crate::receipts::Journal;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fmt::Write as FmtWrite,
    fs::{File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Pool {
    pub hook_time: u32,
    pub list: Vec<Reward>,
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Reward {
    pub bid: u32,
    pub num: u32,
}
impl Pool {
    pub fn parse(value: Value) -> Result<Self, String> {
        let pool: Self =
            serde_json::from_value(value).map_err(|_| "掛機獎勵时间或奖励列表不完整")?;
        pool.rewards()?;
        Ok(pool)
    }
    pub fn rewards(&self) -> Result<BTreeMap<u32, u32>, String> {
        if self.list.len() > usize::from(u16::MAX) {
            return Err("掛機獎勵条目数量超出协议范围".into());
        }
        let mut rewards = BTreeMap::new();
        for row in &self.list {
            if row.bid == 0 || rewards.insert(row.bid, row.num).is_some() {
                return Err("掛機獎勵条目身份无效或重复".into());
            }
        }
        if self.hook_time == 0 && rewards.values().any(|amount| *amount > 0) {
            return Err("掛機时间与奖励不一致".into());
        }
        Ok(rewards)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Receipt {
    version: u8,
    role: (u32, String),
    pending: NullablePending,
}
#[derive(Deserialize)]
#[serde(untagged)]
enum NullablePending {
    Empty(()),
    Pending(Pending),
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Pending {
    command: u16,
    day: u64,
    pool: Pool,
}
fn role_valid(rid: u32, server: &str) -> bool {
    rid > 0 && !server.is_empty() && server.len() <= 256 && !server.chars().any(char::is_control)
}
fn role_json(rid: u32, server: &str) -> Result<String, String> {
    if !role_valid(rid, server) {
        return Err("掛機獎勵旧版角色身份无效".into());
    }
    // Python json.dumps uses ASCII escapes and a space after the tuple's comma.
    let serialized = serde_json::to_string(server).map_err(|_| "掛機獎勵角色无法编码")?;
    let mut escaped = String::new();
    for character in serialized.chars() {
        if character.is_ascii() {
            escaped.push(character);
        } else {
            let mut buffer = [0; 2];
            for part in character.encode_utf16(&mut buffer) {
                write!(escaped, "\\u{part:04x}").map_err(|_| "掛機獎勵角色无法编码")?;
            }
        }
    }
    Ok(format!("[{rid}, {escaped}]"))
}
fn path(folder: &Path, rid: u32, server: &str) -> Result<PathBuf, String> {
    let digest = format!("{:x}", Sha256::digest(role_json(rid, server)?.as_bytes()));
    Ok(folder
        .join("idle_reward_receipts")
        .join(format!("{digest}.json")))
}
fn read(path: &Path, rid: u32, server: &str) -> Result<Option<Vec<u8>>, String> {
    crate::accounts::no_redirect(path).map_err(|_| "掛機獎勵旧版收据路径无效")?;
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err("掛機獎勵旧版收据无法读取，原文件未重置".into()),
    };
    let metadata = file.metadata().map_err(|_| "掛機獎勵旧版收据无法读取")?;
    if !metadata.is_file() || metadata.len() > 65536 {
        return Err("掛機獎勵旧版收据不是有效文件或过大".into());
    }
    let mut bytes = vec![];
    file.take(65537)
        .read_to_end(&mut bytes)
        .map_err(|_| "掛機獎勵旧版收据无法读取")?;
    if bytes.len() > 65536 {
        return Err("掛機獎勵旧版收据过大".into());
    }
    let receipt: Receipt =
        serde_json::from_slice(&bytes).map_err(|_| "掛機獎勵旧版收据损坏，原文件未重置")?;
    if receipt.version != 1 || receipt.role != (rid, server.into()) {
        return Err("掛機獎勵旧版收据身份或版本无效".into());
    }
    if let NullablePending::Pending(pending) = receipt.pending {
        let rewards = pending.pool.rewards()?;
        if pending.command != 13018
            || pending.day > i64::MAX as u64
            || pending.pool.hook_time == 0
            || !rewards.values().any(|amount| *amount > 0)
        {
            return Err("掛機獎勵旧版待核实请求无效，原记录未清除".into());
        }
        if !crate::spending::is_full_approval_active() {
            return Err("掛機獎勵旧版有结果未知的请求，未重复领取".into());
        }
    }
    Ok(Some(bytes))
}

pub struct Guard {
    file: Option<File>,
    receipt_path: PathBuf,
    lock_path: PathBuf,
    snapshot: Option<Vec<u8>>,
    nonce: String,
    rid: u32,
    server: String,
    journal: Journal,
    identity: String,
}

pub(crate) fn preflight(folder: &Path, rid: u32, server: &str) -> Result<(), String> {
    crate::accounts::no_redirect(folder).map_err(|_| "Original idle source is redirected")?;
    if !folder.is_dir() {
        return Err("Original idle source is unavailable".into());
    }
    let receipt = path(folder, rid, server)?;
    crate::accounts::no_redirect(receipt.parent().ok_or("Original idle parent is missing")?)
        .map_err(|_| "Original idle parent is redirected")?;
    let lock = receipt.with_extension("lock");
    crate::accounts::no_redirect(&lock).map_err(|_| "Original idle lock is redirected")?;
    if lock.exists() {
        return Err("Original idle lock blocks dispatch preflight".into());
    }
    read(&receipt, rid, server)?;
    Ok(())
}

impl Guard {
    pub fn acquire(
        folder: &Path,
        rid: u32,
        server: &str,
        journal: Journal,
        receipt_identity: &str,
    ) -> Result<Self, String> {
        if !role_valid(rid, server) {
            return Err("掛機獎勵旧版角色身份无效".into());
        }
        crate::accounts::no_redirect(folder).map_err(|_| "掛機獎勵旧版目录无效")?;
        if !folder.is_dir() {
            return Err("掛機獎勵旧版目录不可用".into());
        }
        journal.ensure_clear(receipt_identity, "hangji")?;
        let receipt_path = path(folder, rid, server)?;
        let parent = receipt_path.parent().ok_or("掛機獎勵旧版目录无效")?;
        crate::accounts::no_redirect(parent).map_err(|_| "掛機獎勵旧版目录无效")?;
        std::fs::create_dir_all(parent).map_err(|_| "掛機獎勵旧版锁目录无法创建")?;
        let lock_path = receipt_path.with_extension("lock");
        crate::accounts::no_redirect(&lock_path).map_err(|_| "掛機獎勵旧版锁路径无效")?;
        let mut file = open_idle_lock(&lock_path,&journal,receipt_identity)
            .map_err(|_| "掛機獎勵旧版已有执行或遗留锁，未重复领取")?;
        let nonce = format!("rust-idle-{}", uuid::Uuid::new_v4().simple());
        file.write_all(nonce.as_bytes())
            .and_then(|_| file.sync_all())
            .map_err(|_| "掛機獎勵旧版锁无法保存，未领取")?;
        let mut guard = Self {
            file: Some(file),
            receipt_path,
            lock_path,
            snapshot: None,
            nonce,
            rid,
            server: server.into(),
            journal,
            identity: receipt_identity.into(),
        };
        guard.snapshot = read(&guard.receipt_path, rid, server)?;
        guard.check(rid, server)?;
        Ok(guard)
    }
    fn owns_lock(&self) -> Result<bool, String> {
        crate::accounts::no_redirect(&self.lock_path).map_err(|_| "掛機獎勵旧版锁路径已变化")?;
        let file = File::open(&self.lock_path).map_err(|_| "掛機獎勵旧版执行锁已变化")?;
        if !file
            .metadata()
            .map_err(|_| "掛機獎勵旧版执行锁无法核查")?
            .is_file()
        {
            return Ok(false);
        }
        let mut bytes = vec![];
        file.take(256)
            .read_to_end(&mut bytes)
            .map_err(|_| "掛機獎勵旧版执行锁无法核查")?;
        Ok(bytes == self.nonce.as_bytes())
    }
    pub fn check(&self, rid: u32, server: &str) -> Result<(), String> {
        self.check_ownership(rid, server)?;
        self.journal.ensure_clear(&self.identity, "hangji")
    }
    // An admitted claim owns its new pending receipt until settlement.
    // Recheck the old client fence without treating that own receipt as foreign.
    pub(crate) fn check_ownership(&self, rid: u32, server: &str) -> Result<(), String> {
        if rid != self.rid || server != self.server || !self.owns_lock()? {
            return Err("掛機獎勵角色或旧版执行锁已变化".into());
        }
        if read(&self.receipt_path, rid, server)? != self.snapshot {
            return Err("掛機獎勵旧版收据已变化，未继续操作".into());
        }
        Ok(())
    }
}
fn open_idle_lock(path:&Path, journal:&Journal, identity:&str)->std::io::Result<File>{
    let fresh=OpenOptions::new().read(true).write(true).create_new(true).open(path);
    #[cfg(windows)]
    if fresh.as_ref().is_err_and(|e|e.kind()==std::io::ErrorKind::AlreadyExists)
        && crate::spending::is_full_approval_active() {
        use std::os::windows::fs::OpenOptionsExt;
        // An active Rust guard keeps its original handle open. Reuse only an
        // abandoned, recognizable Rust nonce, without a delete/recreate race.
        let mut abandoned=OpenOptions::new().read(true).write(true).share_mode(1).open(path)?;
        let meta=abandoned.metadata()?;
        if meta.is_file() && meta.len()==42 && meta.modified()?.elapsed().is_ok_and(|d|d.as_secs()>=600) {
            let mut nonce=String::new();
            abandoned.read_to_string(&mut nonce)?;
            if nonce.strip_prefix("rust-idle-").is_some_and(|id|id.len()==32 && id.bytes().all(|b|b.is_ascii_hexdigit()))
                && journal.ensure_clear(identity,"hangji").is_ok() {
                use std::io::Seek;
                abandoned.rewind()?;
                return Ok(abandoned);
            }
        }
    }
    fresh
}
impl Drop for Guard {
    fn drop(&mut self) {
        self.file.take();
        // A new unknown Rust write must continue to exclude the old Python client.
        if self.journal.ensure_clear(&self.identity, "hangji").is_ok()
            && self.owns_lock().unwrap_or(false)
        {
            let _ = std::fs::remove_file(&self.lock_path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn identity() -> String {
        crate::spending::identity("fixture", "gjx", 7, "fixture").unwrap()
    }
    fn clear() -> Value {
        json!({"version":1,"role":[7,"fixture"],"pending":null})
    }
    fn write_receipt(folder: &Path, value: &Value) -> PathBuf {
        let target = path(folder, 7, "fixture").unwrap();
        std::fs::create_dir_all(target.parent().unwrap()).unwrap();
        std::fs::write(&target, serde_json::to_vec(value).unwrap()).unwrap();
        target
    }
    #[test]
    fn python_paths_and_pool_validation_match_synthetic_contract() {
        let contract: Value =
            serde_json::from_str(include_str!("../../../data/idle-contract.json")).unwrap();
        for case in contract["identities"].as_array().unwrap() {
            let rid = case["rid"].as_u64().unwrap() as u32;
            let server = case["server"].as_str().unwrap();
            assert_eq!(role_json(rid, server).unwrap(), case["pythonJson"]);
            let receipt = path(Path::new("fixture"), rid, server).unwrap();
            assert_eq!(
                receipt.file_stem().unwrap().to_str().unwrap(),
                case["digest"].as_str().unwrap()
            );
        }
        for case in contract["pools"].as_array().unwrap() {
            assert_eq!(
                Pool::parse(case["value"].clone()).is_ok(),
                case["accepted"] == true
            );
        }
    }
    #[cfg(windows)]
    #[test]
    fn daily_shared_original_idle_guard_tracks_only_its_producers_lazy_receipt_creation(){
        let root=tempfile::tempdir().unwrap();let source=root.path().join("legacy");std::fs::create_dir(&source).unwrap();
        let reward=root.path().join("free-rewards-v1.sqlite3");
        let custody=crate::settings::daily_complete::FreeJournalCustody::capture(&reward).unwrap();
        let journal=Journal::new(&reward).with_guildsecret_cross(Some(&source)).unwrap();
        let stale=Journal::new(&reward).with_guildsecret_cross(Some(&source)).unwrap();
        let guard=Guard::acquire(&source,7,"fixture",journal.clone(),&identity()).unwrap();
        assert!(!reward.exists());journal.prepare_dispatch_phase_receipts(&custody).unwrap();
        assert!(stale.ensure_clear(&identity(),"hangji").is_err(),"an unrelated absent witness cannot adopt this producer's file");
        guard.check(7,"fixture").unwrap();custody.current().unwrap();
        let original=std::fs::read(&reward).unwrap();let retained=reward.with_extension("original-held");
        std::fs::rename(&reward,&retained).unwrap();std::fs::write(&reward,&original).unwrap();
        assert!(guard.check(7,"fixture").is_err());assert!(custody.current().is_err());
        assert_eq!(std::fs::read(&reward).unwrap(),original);assert_eq!(std::fs::read(&retained).unwrap(),original);
    }
    #[test]
    fn malformed_pending_and_existing_locks_are_preserved() {
        let folder = tempfile::tempdir().unwrap();
        let journal = Journal::new(&folder.path().join("rust.sqlite3"));
        let receipt = write_receipt(folder.path(), &clear());
        let pending = json!({"version":1,"role":[7,"fixture"],"pending":{
            "command":13018,"day":0,"pool":{"hook_time":600,"list":[{"bid":7,"num":100}]}}});
        let corrupt = [
            b"broken".to_vec(),
            serde_json::to_vec(&pending).unwrap(),
            serde_json::to_vec(&json!({"version":1,"role":[8,"fixture"],"pending":null})).unwrap(),
            br#"{"version":1,"version":1,"role":[7,"fixture"],"pending":null}"#.to_vec(),
            br#"{"version":1,"role":[7,"fixture"]}"#.to_vec(),
            br#"{"version":1,"role":[7,"fixture"],"pending":{"command":13018,"command":13018,"day":1,"pool":{"hook_time":1,"list":[{"bid":7,"num":1}]}}}"#.to_vec(),
        ];
        for bytes in corrupt {
            std::fs::write(&receipt, &bytes).unwrap();
            assert!(
                Guard::acquire(folder.path(), 7, "fixture", journal.clone(), &identity()).is_err()
            );
            assert_eq!(std::fs::read(&receipt).unwrap(), bytes);
            assert!(!receipt.with_extension("lock").exists());
        }
        std::fs::write(&receipt, serde_json::to_vec(&clear()).unwrap()).unwrap();
        let lock = receipt.with_extension("lock");
        std::fs::write(&lock, b"old-stale-lock").unwrap();
        assert!(Guard::acquire(folder.path(), 7, "fixture", journal, &identity()).is_err());
        assert_eq!(std::fs::read(lock).unwrap(), b"old-stale-lock");
    }
    #[test]
    fn guard_excludes_python_and_checks_receipt_role_and_lock_ownership() {
        let folder = tempfile::tempdir().unwrap();
        let journal = Journal::new(&folder.path().join("rust.sqlite3"));
        let receipt = write_receipt(folder.path(), &clear());
        let guard =
            Guard::acquire(folder.path(), 7, "fixture", journal.clone(), &identity()).unwrap();
        assert!(guard.check(7, "fixture").is_ok());
        assert!(guard.check(8, "fixture").is_err());
        assert!(Guard::acquire(folder.path(), 7, "fixture", journal.clone(), &identity()).is_err());
        assert!(OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(receipt.with_extension("lock"))
            .is_err());
        std::fs::write(&receipt, b"changed").unwrap();
        assert!(guard.check(7, "fixture").is_err());
        std::fs::write(
            receipt.with_extension("lock"),
            b"replacement-owned-elsewhere",
        )
        .unwrap();
        drop(guard);
        assert_eq!(
            std::fs::read(receipt.with_extension("lock")).unwrap(),
            b"replacement-owned-elsewhere"
        );
    }
    #[test]
    fn fresh_unknown_journal_keeps_own_lock_after_guard_drop_and_restart() {
        let folder = tempfile::tempdir().unwrap();
        let journal = Journal::new(&folder.path().join("rust.sqlite3"));
        let receipt = path(folder.path(), 7, "fixture").unwrap();
        let guard =
            Guard::acquire(folder.path(), 7, "fixture", journal.clone(), &identity()).unwrap();
        let permit = journal
            .reserve(
                &identity(),
                crate::receipts::FreeAction::IdleReward,
                "fixture",
                1793621877,
                &json!({"pool":{"hook_time":600,"list":[{"bid":7,"num":100}]}}),
            )
            .unwrap();
        drop(permit);
        drop(guard);
        let lock = receipt.with_extension("lock");
        let bytes = std::fs::read(&lock).unwrap();
        let reopened = Journal::new(&folder.path().join("rust.sqlite3"));
        assert!(Guard::acquire(folder.path(), 7, "fixture", reopened, &identity()).is_err());
        assert_eq!(std::fs::read(lock).unwrap(), bytes);
    }
    #[test]
    fn no_old_record_is_created_and_clear_guard_removes_only_its_new_lock() {
        let folder = tempfile::tempdir().unwrap();
        let journal = Journal::new(&folder.path().join("rust.sqlite3"));
        let receipt = path(folder.path(), 7, "fixture").unwrap();
        let guard = Guard::acquire(folder.path(), 7, "fixture", journal, &identity()).unwrap();
        assert!(!receipt.exists());
        assert!(receipt.with_extension("lock").exists());
        drop(guard);
        assert!(!receipt.exists());
        assert!(!receipt.with_extension("lock").exists());
    }
    #[test]
    fn ownership_checks_allow_own_pending_but_still_reject_changed_legacy_receipt() {
        let folder = tempfile::tempdir().unwrap();
        let journal = Journal::new(&folder.path().join("rust.sqlite3"));
        let guard =
            Guard::acquire(folder.path(), 7, "fixture", journal.clone(), &identity()).unwrap();
        let permit = journal
            .reserve(
                &identity(),
                crate::receipts::FreeAction::IdleReward,
                "owned-pending",
                1793621877,
                &json!({"pool":{"hook_time":600,"list":[{"bid":7,"num":1}]}}),
            )
            .unwrap();
        assert!(guard.check(7, "fixture").is_err());
        assert!(guard.check_ownership(7, "fixture").is_ok());
        write_receipt(folder.path(), &clear());
        assert!(guard.check_ownership(7, "fixture").is_err());
        drop(permit);
        drop(guard);
        assert!(path(folder.path(), 7, "fixture")
            .unwrap()
            .with_extension("lock")
            .exists());
    }
}
