//! Python-compatible gift-code receipts and exclusive-create locks.
use crate::{
    giftcode_sources::CanonicalCode,
    receipts::gift_codes::{GiftPermit, MirrorFinalization},
};
use serde::{Deserialize, Deserializer, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fmt::Write as FmtWrite,
    fs::{File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
};

const MAX_BYTES: usize = 65536;
const MAX_CODES: usize = 200;

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub(crate) enum Status {
    #[serde(rename = "pending")]
    Pending,
    #[serde(rename = "accepted")]
    Accepted,
    #[serde(rename = "alreadyClaimed")]
    AlreadyClaimed,
}
impl Status {
    pub(crate) fn terminal(self) -> bool {
        self != Self::Pending
    }
}

#[derive(Default, Clone)]
struct ReceiptMap(BTreeMap<CanonicalCode, Status>);
impl<'de> Deserialize<'de> for ReceiptMap {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct MapVisitor;
        impl<'de> serde::de::Visitor<'de> for MapVisitor {
            type Value = ReceiptMap;
            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("an original gift-code receipt map")
            }
            fn visit_map<M: serde::de::MapAccess<'de>>(
                self,
                mut access: M,
            ) -> Result<Self::Value, M::Error> {
                let mut map = BTreeMap::new();
                while let Some((code, status)) = access.next_entry::<CanonicalCode, Status>()? {
                    if map.insert(code, status).is_some() || map.len() > MAX_CODES {
                        return Err(serde::de::Error::custom(
                            "duplicate or excess gift-code receipt",
                        ));
                    }
                }
                Ok(ReceiptMap(map))
            }
        }
        deserializer.deserialize_map(MapVisitor)
    }
}

pub(crate) fn role_digest(rid: u32, server: &str) -> Result<String, String> {
    Ok(format!(
        "{:x}",
        Sha256::digest(role_json(rid, server)?.as_bytes())
    ))
}
fn role_json(rid: u32, server: &str) -> Result<String, String> {
    if rid == 0 || server.is_empty() || server.len() > 1024 {
        return Err("禮包碼角色身份不完整".into());
    }
    let mut escaped = String::from("\"");
    for character in server.chars() {
        match character {
            '"' => escaped.push_str("\\\""),
            '\\' => escaped.push_str("\\\\"),
            '\u{8}' => escaped.push_str("\\b"),
            '\u{c}' => escaped.push_str("\\f"),
            '\n' => escaped.push_str("\\n"),
            '\r' => escaped.push_str("\\r"),
            '\t' => escaped.push_str("\\t"),
            ' '..='~' => escaped.push(character),
            _ => {
                let mut buffer = [0; 2];
                for unit in character.encode_utf16(&mut buffer) {
                    write!(escaped, "\\u{unit:04x}").map_err(|_| "禮包碼角色无法编码")?;
                }
            }
        }
    }
    escaped.push('"');
    Ok(format!("[{rid}, {escaped}]"))
}
fn digest(raw: Option<&[u8]>) -> String {
    match raw {
        Some(raw) => format!("{:x}", Sha256::digest(raw)),
        None => "missing".into(),
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct MapProof {
    path: String,
    sha256: String,
    raw: Option<String>,
}
impl MapProof {
    fn new(path: &Path, raw: Option<&[u8]>) -> Result<Self, String> {
        let path = path.to_str().ok_or("禮包碼收据路径无法编码")?.to_owned();
        Ok(Self {
            path,
            sha256: digest(raw),
            raw: raw
                .map(|raw| {
                    std::str::from_utf8(raw)
                        .map(str::to_owned)
                        .map_err(|_| "禮包碼旧版收据不是有效UTF-8".to_owned())
                })
                .transpose()?,
        })
    }
    pub(crate) fn validate(&self) -> Result<BTreeMap<CanonicalCode, Status>, String> {
        if self.path.is_empty()
            || self.path.len() > 32768
            || self.sha256 != digest(self.raw.as_deref().map(str::as_bytes))
        {
            return Err("禮包碼原始收据证据无效".into());
        }
        parse(self.raw.as_deref().map(str::as_bytes)).map(|map| map.0)
    }
    pub(crate) fn validate_role(
        &self,
        role: &str,
    ) -> Result<BTreeMap<CanonicalCode, Status>, String> {
        let path = Path::new(&self.path);
        let expected = format!("{role}.json");
        if path.file_name().and_then(|name| name.to_str()) != Some(expected.as_str())
            || path
                .parent()
                .and_then(Path::file_name)
                .and_then(|name| name.to_str())
                != Some("giftcode_receipts")
        {
            return Err("禮包碼原始收据路径与角色不匹配".into());
        }
        self.validate()
    }
    pub(crate) fn same_location(&self, other: &Self) -> bool {
        self.path == other.path
    }
}

#[derive(Clone)]
pub(crate) struct VerifiedLegacyTerminal {
    role: String,
    code: CanonicalCode,
    status: Status,
    map: MapProof,
}
impl VerifiedLegacyTerminal {
    pub(crate) fn role(&self) -> &str {
        &self.role
    }
    pub(crate) fn code(&self) -> &CanonicalCode {
        &self.code
    }
    pub(crate) fn status(&self) -> Status {
        self.status
    }
    pub(crate) fn map(&self) -> &MapProof {
        &self.map
    }
}

#[derive(Clone)]
pub(crate) struct ReservationContext {
    role: String,
    code: CanonicalCode,
    lock_nonce: String,
    map: MapProof,
    previous: BTreeMap<CanonicalCode, Status>,
}
impl ReservationContext {
    pub(crate) fn role(&self) -> &str {
        &self.role
    }
    pub(crate) fn code(&self) -> &CanonicalCode {
        &self.code
    }
    pub(crate) fn nonce(&self) -> &str {
        &self.lock_nonce
    }
    pub(crate) fn map(&self) -> &MapProof {
        &self.map
    }
    pub(crate) fn validate(&self) -> Result<(), String> {
        if self.map.validate_role(&self.role)? != self.previous
            || self.previous.len() >= MAX_CODES
            || self.previous.contains_key(&self.code)
            || self
                .previous
                .values()
                .any(|status| *status == Status::Pending)
            || !self.lock_nonce.starts_with("rust-giftcode-")
        {
            return Err("禮包碼旧版保留上下文已变化".into());
        }
        Ok(())
    }
}

pub(crate) struct VerifiedMirrorPending {
    role: String,
    code: CanonicalCode,
    attempt: String,
    nonce: String,
    snapshot: MapProof,
}
impl VerifiedMirrorPending {
    pub(crate) fn matches(
        &self,
        role: &str,
        code: &CanonicalCode,
        attempt: &str,
        nonce: &str,
    ) -> bool {
        self.role == role && &self.code == code && self.attempt == attempt && self.nonce == nonce
    }
    pub(crate) fn proof(&self) -> &MapProof {
        &self.snapshot
    }
}

struct OwnedAttempt {
    id: String,
    code: CanonicalCode,
    pending: bool,
}
pub struct Guard {
    file: Option<File>,
    receipt_path: PathBuf,
    lock_path: PathBuf,
    snapshot: Option<Vec<u8>>,
    map: ReceiptMap,
    nonce: String,
    role: String,
    rid: u32,
    server: String,
    retain_lock: bool,
    armed: bool,
    active: Option<OwnedAttempt>,
    #[cfg(test)]
    fail_prepare: bool,
    #[cfg(test)]
    fail_finalize: bool,
}

fn parse(raw: Option<&[u8]>) -> Result<ReceiptMap, String> {
    let Some(raw) = raw else {
        return Ok(ReceiptMap::default());
    };
    if raw.len() > MAX_BYTES {
        return Err("禮包碼旧版收据超过64KB，原文件未重置".into());
    }
    let bytes = raw.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(raw);
    serde_json::from_slice(bytes).map_err(|_| "禮包碼旧版收据损坏，原文件未重置".into())
}
fn read(path: &Path) -> Result<Option<Vec<u8>>, String> {
    crate::accounts::no_redirect(path).map_err(|_| "禮包碼旧版收据路径无效")?;
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err("禮包碼旧版收据无法读取，原文件未重置".into()),
    };
    let before = file.metadata().map_err(|_| "禮包碼旧版收据状态无法读取")?;
    if !before.is_file() || before.len() > MAX_BYTES as u64 {
        return Err("禮包碼旧版收据不是普通文件或过大".into());
    }
    let mut raw = vec![];
    let mut file = file.take(MAX_BYTES as u64 + 1);
    file.read_to_end(&mut raw)
        .map_err(|_| "禮包碼旧版收据无法完整读取")?;
    let after = file
        .get_ref()
        .metadata()
        .map_err(|_| "禮包碼旧版收据状态无法读取")?;
    if before.len() != after.len()
        || before.modified().ok() != after.modified().ok()
        || raw.len() as u64 != after.len()
        || raw.len() > MAX_BYTES
    {
        return Err("禮包碼旧版收据读取期间发生变化".into());
    }
    parse(Some(&raw))?;
    Ok(Some(raw))
}
impl Guard {
    pub fn acquire(folder: &Path, rid: u32, server: &str) -> Result<Self, String> {
        let role = role_digest(rid, server)?;
        crate::accounts::no_redirect(folder).map_err(|_| "禮包碼旧版目录无效")?;
        if !folder.is_dir() {
            return Err("禮包碼旧版目录不可用".into());
        }
        let parent = folder.join("giftcode_receipts");
        crate::accounts::no_redirect(&parent).map_err(|_| "禮包碼旧版目录无效")?;
        std::fs::create_dir_all(&parent).map_err(|_| "禮包碼旧版收据目录无法创建")?;
        let receipt_path = parent.join(format!("{role}.json"));
        let lock_path = receipt_path.with_extension("lock");
        crate::accounts::no_redirect(&lock_path).map_err(|_| "禮包碼旧版锁路径无效")?;
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .open(&lock_path)
            .map_err(|_| "禮包碼旧版已有执行或遗留锁，未重复兑换")?;
        let mut guard = Self {
            file: Some(file),
            receipt_path,
            lock_path,
            snapshot: None,
            map: ReceiptMap::default(),
            nonce: format!("rust-giftcode-{}", uuid::Uuid::new_v4().simple()),
            role,
            rid,
            server: server.into(),
            retain_lock: false,
            armed: false,
            active: None,
            #[cfg(test)]
            fail_prepare: false,
            #[cfg(test)]
            fail_finalize: false,
        };
        guard
            .file
            .as_mut()
            .ok_or("禮包碼旧版锁不可用")?
            .write_all(guard.nonce.as_bytes())
            .and_then(|_| guard.file.as_ref().unwrap().sync_all())
            .map_err(|_| "禮包碼旧版锁无法保存，未兑换")?;
        guard.snapshot = read(&guard.receipt_path)?;
        guard.map = parse(guard.snapshot.as_deref())?;
        guard.check(rid, server)?;
        if guard
            .map
            .0
            .values()
            .any(|status| *status == Status::Pending)
        {
            return Err("禮包碼旧版有结果未知的兑换，未重复发送".into());
        }
        Ok(guard)
    }
    pub(crate) fn role(&self) -> &str {
        &self.role
    }
    fn owns_lock(&self) -> Result<bool, String> {
        crate::accounts::no_redirect(&self.lock_path).map_err(|_| "禮包碼执行锁路径已变化")?;
        let file = File::open(&self.lock_path).map_err(|_| "禮包碼执行锁已变化")?;
        let metadata = file.metadata().map_err(|_| "禮包碼执行锁状态无法核查")?;
        if !metadata.is_file() || metadata.len() > 256 {
            return Ok(false);
        }
        let mut raw = vec![];
        file.take(257)
            .read_to_end(&mut raw)
            .map_err(|_| "禮包碼执行锁无法核查")?;
        Ok(raw == self.nonce.as_bytes())
    }
    pub fn check(&self, rid: u32, server: &str) -> Result<(), String> {
        if self.rid != rid || self.server != server || !self.owns_lock()? {
            return Err("禮包碼角色或旧版执行锁已变化".into());
        }
        if read(&self.receipt_path)? != self.snapshot {
            return Err("禮包碼旧版收据已变化，未继续兑换".into());
        }
        Ok(())
    }
    pub(crate) fn terminals(&self) -> Result<Vec<VerifiedLegacyTerminal>, String> {
        self.check(self.rid, &self.server)?;
        let proof = MapProof::new(&self.receipt_path, self.snapshot.as_deref())?;
        Ok(self
            .map
            .0
            .iter()
            .filter(|(_, status)| status.terminal())
            .map(|(code, status)| VerifiedLegacyTerminal {
                role: self.role.clone(),
                code: code.clone(),
                status: *status,
                map: proof.clone(),
            })
            .collect())
    }
    pub(crate) fn status(&self, code: &CanonicalCode) -> Option<Status> {
        self.map.0.get(code).copied()
    }
    pub(crate) fn reserve_context(
        &mut self,
        code: &CanonicalCode,
    ) -> Result<ReservationContext, String> {
        self.check(self.rid, &self.server)?;
        if self.armed
            || self.active.is_some()
            || self.map.0.values().any(|status| *status == Status::Pending)
        {
            return Err("禮包碼有未完成的原版镜像，未继续兑换".into());
        }
        let context = ReservationContext {
            role: self.role.clone(),
            code: code.clone(),
            lock_nonce: self.nonce.clone(),
            map: MapProof::new(&self.receipt_path, self.snapshot.as_deref())?,
            previous: self.map.0.clone(),
        };
        context.validate()?;
        // A database commit failure is not proof that no reservation was committed.
        self.retain_lock = true;
        self.armed = true;
        Ok(context)
    }
    pub(crate) fn bind(&mut self, permit: &GiftPermit) -> Result<(), String> {
        self.check(self.rid, &self.server)?;
        if !self.armed
            || self.active.is_some()
            || !permit.matches_context(&self.role, &self.nonce, &self.current_proof()?)
        {
            return Err("禮包碼原版镜像与本次凭据不匹配".into());
        }
        self.active = Some(OwnedAttempt {
            id: permit.id().into(),
            code: permit.code().clone(),
            pending: false,
        });
        self.armed = false;
        Ok(())
    }
    fn current_proof(&self) -> Result<MapProof, String> {
        MapProof::new(&self.receipt_path, self.snapshot.as_deref())
    }
    fn replace(&mut self, map: ReceiptMap) -> Result<(), String> {
        self.check(self.rid, &self.server)?;
        if map.0.len() > MAX_CODES {
            return Err("禮包碼原版收据已达200个上限，未发送兑换".into());
        }
        let output = serde_json::to_vec_pretty(&map.0).map_err(|_| "禮包碼收据无法编码")?;
        if output.len() > MAX_BYTES {
            return Err("禮包碼原版收据超过64KB，未继续".into());
        }
        let parent = self.receipt_path.parent().ok_or("禮包碼收据目录无效")?;
        let mut staged =
            tempfile::NamedTempFile::new_in(parent).map_err(|_| "禮包碼收据暂存失败")?;
        staged
            .write_all(&output)
            .and_then(|_| staged.as_file().sync_all())
            .map_err(|_| "禮包碼收据无法持久保存")?;
        self.check(self.rid, &self.server)?;
        staged
            .persist(&self.receipt_path)
            .map_err(|_| "禮包碼收据无法原子替换，未继续")?;
        self.snapshot = Some(output);
        self.map = map;
        self.check(self.rid, &self.server)?;
        Ok(())
    }
    pub(crate) fn prepare(&mut self, permit: &GiftPermit) -> Result<VerifiedMirrorPending, String> {
        self.check(self.rid, &self.server)?;
        let active = self.active.as_ref().ok_or("禮包碼没有本次原版镜像保留")?;
        if active.id != permit.id()
            || &active.code != permit.code()
            || active.pending
            || !permit.matches_context(&self.role, &self.nonce, &self.current_proof()?)
        {
            return Err("禮包碼原版镜像保留已变化".into());
        }
        #[cfg(test)]
        if self.fail_prepare {
            return Err("synthetic pending persistence failure".into());
        }
        let mut map = self.map.clone();
        if map
            .0
            .insert(permit.code().clone(), Status::Pending)
            .is_some()
        {
            return Err("禮包碼原版记录已存在，未覆盖".into());
        }
        self.replace(map)?;
        self.active.as_mut().unwrap().pending = true;
        let verified = VerifiedMirrorPending {
            role: self.role.clone(),
            code: permit.code().clone(),
            attempt: permit.id().into(),
            nonce: self.nonce.clone(),
            snapshot: self.current_proof()?,
        };
        self.check_pending(&verified, permit)?;
        Ok(verified)
    }
    pub(crate) fn check_pending(
        &self,
        pending: &VerifiedMirrorPending,
        permit: &GiftPermit,
    ) -> Result<(), String> {
        self.check(self.rid, &self.server)?;
        if !pending.matches(&self.role, permit.code(), permit.id(), &self.nonce)
            || pending.snapshot != self.current_proof()?
            || self.active.as_ref().is_none_or(|active| {
                active.id != permit.id() || &active.code != permit.code() || !active.pending
            })
            || self.map.0.get(permit.code()) != Some(&Status::Pending)
        {
            return Err("禮包碼原版待核实镜像不匹配，未发送".into());
        }
        Ok(())
    }
    pub(crate) fn finalize(&mut self, proof: &MirrorFinalization) -> Result<(), String> {
        self.check(self.rid, &self.server)?;
        let active = self.active.as_ref().ok_or("禮包碼没有可完成的原版镜像")?;
        if !active.pending
            || !proof.matches(&self.role, &active.code, &active.id, &self.nonce)
            || self.map.0.get(&active.code) != Some(&Status::Pending)
            || proof.pending_proof() != &self.current_proof()?
        {
            return Err("禮包碼原版镜像完成凭据不匹配".into());
        }
        #[cfg(test)]
        if self.fail_finalize {
            return Err("synthetic terminal mirror failure".into());
        }
        let mut map = self.map.clone();
        if let Some(status) = proof.status() {
            map.0.insert(active.code.clone(), status);
        } else {
            map.0.remove(&active.code);
        }
        self.replace(map)?;
        self.active = None;
        Ok(())
    }
    pub fn finish_clean(&mut self) -> Result<(), String> {
        self.check(self.rid, &self.server)?;
        if self.armed
            || self.active.is_some()
            || self.map.0.values().any(|status| *status == Status::Pending)
        {
            return Err("禮包碼原版镜像尚未完成，执行锁已保留".into());
        }
        self.file.take();
        if !self.owns_lock()? {
            return Err("禮包碼执行锁所有者已变化，未清除".into());
        }
        std::fs::remove_file(&self.lock_path).map_err(|_| "禮包碼执行锁未能释放")?;
        self.retain_lock = true;
        Ok(())
    }
    #[cfg(test)]
    pub(crate) fn inject_prepare_failure(&mut self) {
        self.fail_prepare = true;
    }
    #[cfg(test)]
    pub(crate) fn inject_finalize_failure(&mut self) {
        self.fail_finalize = true;
    }
}
impl Drop for Guard {
    fn drop(&mut self) {
        self.file.take();
        if !self.retain_lock && self.owns_lock().unwrap_or(false) {
            let _ = std::fs::remove_file(&self.lock_path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};
    fn code(value: &str) -> CanonicalCode {
        serde_json::from_value(json!(value)).unwrap()
    }
    fn target(folder: &Path, rid: u32, server: &str) -> PathBuf {
        folder
            .join("giftcode_receipts")
            .join(format!("{}.json", role_digest(rid, server).unwrap()))
    }
    #[test]
    fn role_hash_matches_python_ascii_del_bmp_and_non_bmp_escaping() {
        let contract: Value =
            serde_json::from_str(include_str!("../../../data/giftcode-contract.json")).unwrap();
        for case in contract["identities"].as_array().unwrap() {
            let rid = case["rid"].as_u64().unwrap() as u32;
            let server = case["server"].as_str().unwrap();
            assert_eq!(role_json(rid, server).unwrap(), case["pythonJson"]);
            assert_eq!(role_digest(rid, server).unwrap(), case["digest"]);
        }
    }
    #[test]
    fn malformed_originals_and_foreign_existence_locks_are_preserved() {
        let folder = tempfile::tempdir().unwrap();
        let path = target(folder.path(), 7, "ns_300");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        for raw in [
            b"broken".to_vec(),
            br#"{"FIXTURE":"accepted","FIXTURE":"accepted"}"#.to_vec(),
            br#"{"lower":"accepted"}"#.to_vec(),
            br#"{"FIXTURE":"unknown"}"#.to_vec(),
            br#"{"FIXTURE":"pending"}"#.to_vec(),
            vec![b' '; MAX_BYTES + 1],
        ] {
            std::fs::write(&path, &raw).unwrap();
            assert!(Guard::acquire(folder.path(), 7, "ns_300").is_err());
            assert_eq!(std::fs::read(&path).unwrap(), raw);
            assert!(!path.with_extension("lock").exists());
        }
        std::fs::write(&path, b"{}").unwrap();
        std::fs::write(path.with_extension("lock"), b"").unwrap();
        assert!(Guard::acquire(folder.path(), 7, "ns_300").is_err());
        assert_eq!(std::fs::read(path.with_extension("lock")).unwrap(), b"");
    }
    #[test]
    fn native_receipt_map_capacity_is_checked_before_any_new_reservation() {
        let folder = tempfile::tempdir().unwrap();
        let path = target(folder.path(), 7, "ns_300");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let entries: BTreeMap<_, _> = (0..MAX_CODES)
            .map(|index| (format!("FIXTURE_{index}"), "accepted"))
            .collect();
        std::fs::write(&path, serde_json::to_vec(&entries).unwrap()).unwrap();
        let mut guard = Guard::acquire(folder.path(), 7, "ns_300").unwrap();
        assert_eq!(guard.terminals().unwrap().len(), MAX_CODES);
        assert!(guard.reserve_context(&code("EXTRA")).is_err());
        guard.finish_clean().unwrap();
        assert!(!path.with_extension("lock").exists());
    }
    #[test]
    fn plain_guard_drops_only_own_lock_and_never_rewrites_a_source_receipt() {
        let folder = tempfile::tempdir().unwrap();
        let path = target(folder.path(), 7, "ns_300");
        let guard = Guard::acquire(folder.path(), 7, "ns_300").unwrap();
        assert!(!path.exists());
        assert!(OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(path.with_extension("lock"))
            .is_err());
        drop(guard);
        assert!(!path.exists());
        assert!(!path.with_extension("lock").exists());
        let guard = Guard::acquire(folder.path(), 7, "ns_300").unwrap();
        std::fs::write(path.with_extension("lock"), b"foreign").unwrap();
        drop(guard);
        assert_eq!(
            std::fs::read(path.with_extension("lock")).unwrap(),
            b"foreign"
        );
    }
    #[test]
    fn armed_admission_or_original_drift_cannot_be_cleaned_by_drop() {
        let folder = tempfile::tempdir().unwrap();
        let path = target(folder.path(), 7, "ns_300");
        let mut guard = Guard::acquire(folder.path(), 7, "ns_300").unwrap();
        guard.reserve_context(&code("FIXTURE")).unwrap();
        drop(guard);
        assert!(path.with_extension("lock").exists());
        let another = tempfile::tempdir().unwrap();
        let other_path = target(another.path(), 7, "ns_300");
        let guard = Guard::acquire(another.path(), 7, "ns_300").unwrap();
        std::fs::write(&other_path, b"{}").unwrap();
        assert!(guard.check(7, "ns_300").is_err());
        drop(guard);
        assert_eq!(std::fs::read(other_path).unwrap(), b"{}");
    }
    #[cfg(windows)]
    #[test]
    fn redirected_receipt_directory_is_rejected_without_touching_target() {
        let folder = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let link = folder.path().join("giftcode_receipts");
        let marker = outside.path().join("preserve.txt");
        std::fs::write(&marker, b"fixture original").unwrap();
        let status = std::process::Command::new("powershell")
            .args([
                "-NoProfile", "-NonInteractive", "-Command",
                "New-Item -ItemType Junction -Path $env:NVSHEN_FIXTURE_LINK -Target $env:NVSHEN_FIXTURE_TARGET -ErrorAction Stop | Out-Null",
            ])
            .env("NVSHEN_FIXTURE_LINK", &link)
            .env("NVSHEN_FIXTURE_TARGET", outside.path())
            .status()
            .unwrap();
        assert!(status.success(), "fixture junction creation must succeed");
        assert!(Guard::acquire(folder.path(), 7, "ns_300").is_err());
        assert_eq!(std::fs::read(&marker).unwrap(), b"fixture original");
        assert_eq!(std::fs::read_dir(outside.path()).unwrap().count(), 1);
        std::fs::remove_dir(&link).unwrap();
        assert!(outside.path().is_dir());
    }
}
