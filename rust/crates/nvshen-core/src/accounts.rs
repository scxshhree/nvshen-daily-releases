//! Explicit account saves in a separate protected store. Legacy imports never modify their source.
use crate::{
    credentials,
    login::{gateway::Role, validate_input, Channel},
};
use fs2::FileExt;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
};
use thiserror::Error;
use zeroize::Zeroizing;

mod admission;
mod legacy_import;
pub(crate) mod migration;
mod role_cache;
pub use role_cache::RoleCache;
pub(crate) use role_cache::cached_bindings;
pub use admission::{AccountGuard, BatchSelection, SelectedLogin, SendPermit};
pub use legacy_import::{ImportBinding, ImportReceipt, LegacyImport};
pub(crate) use admission::stonedun_origin::AccountSourceMarker;
pub(crate) use admission::festivalclaim_aliases::RewardRoleAliases;

const MAX_BYTES: usize = 4 * 1024 * 1024;
pub const LEGACY_ACCOUNT_IMPORT_MAX_BYTES: usize = MAX_BYTES;
const MAX_ACCOUNTS: usize = 1000;

#[cfg(all(test, windows))]
thread_local! {
    static DOCUMENT_PARSES323: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum Error {
    #[error("账号库格式无效，原文件未修改")]
    Invalid,
    #[error("账号库不可用，原文件未修改")]
    Storage,
    #[error("账号库正在由其他窗口保存，请稍后重试")]
    Busy,
    #[error("账号资料已变化，请刷新后重试")]
    Changed,
    #[error("该账号及渠道已存在，未覆盖原资料")]
    Duplicate,
    #[error("所选账号不存在，请刷新")]
    Missing,
    #[error("本地密码无法读取，请使用原 Windows 用户或重新填写密码")]
    Credential,
    #[error("此账号文件使用设备专属的密码保护，请在原设备导入后使用加密迁移包")]
    LegacyProtected,
    #[error("账号库路径包含重定向，未读取或保存")]
    Redirect,
    #[error("只能恢复本次预览中仍未绑定的旧主角色")]
    ImportSelection,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Binding {
    pub rid: u32,
    pub server_id: String,
    pub name: String,
}

impl Binding {
    pub(crate) fn valid(&self) -> bool {
        self.rid > 0
            && crate::login::directory::valid_server_id(&self.server_id)
            && !self.name.trim().is_empty()
            && self.name.len() <= 512
    }
}

impl From<&Role> for Binding {
    fn from(role: &Role) -> Self {
        Self {
            rid: role.rid,
            server_id: role.server_id.clone(),
            name: role.name.clone(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Summary {
    pub id: String,
    pub account: String,
    pub channel: Channel,
    pub note: String,
    pub enabled: bool,
    pub primary_role: Option<Binding>,
    pub has_password: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub revision: Option<String>,
    pub accounts: Vec<Summary>,
}

// Password-bearing types intentionally do not implement Serialize or Debug.
pub struct LoginAccount {
    pub account: Zeroizing<String>,
    pub password: Zeroizing<String>,
    pub channel: Channel,
    pub binding: Option<Binding>,
}

pub struct NewAccount {
    pub account: String,
    pub password: Zeroizing<String>,
    pub channel: Channel,
    pub note: String,
    pub enabled: bool,
    pub binding: Option<Binding>,
}

pub struct EditAccount {
    pub account: String,
    pub channel: Channel,
    pub note: String,
    pub enabled: bool,
    pub password: Option<Zeroizing<String>>,
    pub clear_binding: bool,
}

impl NewAccount {
    pub fn temporary(account: String, password: String, channel: Channel) -> Self {
        Self {
            account,
            password: Zeroizing::new(password),
            channel,
            note: String::new(),
            enabled: true,
            binding: None,
        }
    }
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Document {
    schema: u8,
    accounts: Vec<Stored>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Stored {
    id: String,
    account: String,
    channel: Channel,
    note: String,
    enabled: bool,
    primary_role: Option<Binding>,
    password_protected: String,
    has_password: bool,
    extra_protected: Option<String>,
}

impl Stored {
    fn summary(&self) -> Summary {
        Summary {
            id: self.id.clone(),
            account: self.account.clone(),
            channel: self.channel,
            note: self.note.clone(),
            enabled: self.enabled,
            primary_role: self.primary_role.clone(),
            has_password: self.has_password,
        }
    }
    fn valid(&self) -> bool {
        uuid::Uuid::parse_str(&self.id).is_ok()
            && valid_account(&self.account)
            && self.note.len() <= 2048
            && self.primary_role.as_ref().is_none_or(Binding::valid)
            && credentials::has_native_prefix(&self.password_protected)
            && self
                .extra_protected
                .as_ref()
                .is_none_or(|s| credentials::has_native_prefix(s))
    }
}

fn valid_account(account: &str) -> bool {
    !account.is_empty()
        && account.len() <= 256
        && account.trim() == account
        && !account.chars().any(|c| matches!(c, '\0' | '\r' | '\n'))
}

fn digest(raw: &[u8]) -> String {
    format!("{:x}", Sha256::digest(raw))
}

pub(crate) fn no_redirect(path: &Path) -> Result<(), Error> {
    for component in path.ancestors() {
        match fs::symlink_metadata(component) {
            Ok(metadata) => {
                let mut redirected = metadata.file_type().is_symlink();
                #[cfg(windows)]
                {
                    use std::os::windows::fs::MetadataExt;
                    redirected |= metadata.file_attributes() & 0x400 != 0;
                }
                if redirected {
                    return Err(Error::Redirect);
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return Err(Error::Storage),
        }
    }
    Ok(())
}

fn read_file(path: &Path) -> Result<Option<Zeroizing<Vec<u8>>>, Error> {
    no_redirect(path)?;
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(Error::Storage),
    };
    if !file.metadata().map_err(|_| Error::Storage)?.is_file() {
        return Err(Error::Invalid);
    }
    let mut raw = Zeroizing::new(Vec::new());
    file.take((MAX_BYTES + 1) as u64)
        .read_to_end(&mut raw)
        .map_err(|_| Error::Storage)?;
    if raw.len() > MAX_BYTES {
        return Err(Error::Invalid);
    }
    Ok(Some(raw))
}

fn document(raw: Option<&[u8]>) -> Result<Document, Error> {
    let Some(raw) = raw else {
        return Ok(Document {
            schema: 1,
            accounts: Vec::new(),
        });
    };
    #[cfg(all(test, windows))]
    DOCUMENT_PARSES323.with(|parses| {
        if let Some(count) = parses.get() { parses.set(Some(count.saturating_add(1))); }
    });
    let document: Document = serde_json::from_slice(raw).map_err(|_| Error::Invalid)?;
    if document.schema != 1 || document.accounts.len() > MAX_ACCOUNTS {
        return Err(Error::Invalid);
    }
    let mut ids = HashSet::new();
    let mut keys = HashSet::new();
    for row in &document.accounts {
        if !row.valid()
            || !ids.insert(&row.id)
            || !keys.insert((row.channel.id(), row.account.as_str()))
        {
            return Err(Error::Invalid);
        }
    }
    Ok(document)
}

pub(crate) fn primary_bindings(raw: &[u8]) -> Result<Vec<Binding>, Error> {
    Ok(document(Some(raw))?.accounts.into_iter().filter_map(|row| row.primary_role).collect())
}

#[derive(Clone)]
pub struct Store {
    path: PathBuf,
}

impl Store {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    pub fn snapshot(&self) -> Result<Snapshot, Error> {
        let raw = read_file(&self.path)?;
        let document = document(raw.as_deref().map(Vec::as_slice))?;
        Ok(Snapshot {
            revision: raw.as_ref().map(|r| digest(r)),
            accounts: document.accounts.iter().map(Stored::summary).collect(),
        })
    }

    fn update(
        &self,
        expected: Option<&str>,
        operation: impl FnOnce(&mut Document) -> Result<(), Error>,
    ) -> Result<Snapshot, Error> {
        self.update_if_changed(expected, |document| {
            operation(document)?;
            Ok(true)
        })
    }

    fn update_if_changed(
        &self,
        expected: Option<&str>,
        operation: impl FnOnce(&mut Document) -> Result<bool, Error>,
    ) -> Result<Snapshot, Error> {
        let _transfer = crate::migration::generation::write_lease(&self.path).map_err(|_| Error::Busy)?;
        no_redirect(&self.path)?;
        let parent = self
            .path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .ok_or(Error::Storage)?;
        fs::create_dir_all(parent).map_err(|_| Error::Storage)?;
        let lock_path = self.path.with_extension("lock");
        no_redirect(&lock_path)?;
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(lock_path)
            .map_err(|_| Error::Storage)?;
        lock.try_lock_exclusive().map_err(|_| Error::Busy)?;
        let _transfer_after_lock = crate::migration::generation::write_lease(&self.path).map_err(|_| Error::Busy)?;
        let raw = read_file(&self.path)?;
        let actual = raw.as_ref().map(|r| digest(r));
        if actual.as_deref() != expected {
            return Err(Error::Changed);
        }
        let mut document = document(raw.as_deref().map(Vec::as_slice))?;
        if !operation(&mut document)? {
            return Ok(Snapshot {
                revision: actual,
                accounts: document.accounts.iter().map(Stored::summary).collect(),
            });
        }
        if document.accounts.len() > MAX_ACCOUNTS {
            return Err(Error::Invalid);
        }
        let output = serde_json::to_vec_pretty(&document).map_err(|_| Error::Invalid)?;
        if output.len() > MAX_BYTES {
            return Err(Error::Invalid);
        }
        // Recovery bytes are already protected. Never create a plaintext legacy backup.
        if let Some(raw) = &raw {
            let backup = self
                .path
                .with_file_name(format!("accounts-{}.recovery", digest(raw)));
            no_redirect(&backup)?;
            if backup.exists() {
                if read_file(&backup)?.as_deref().map(Vec::as_slice) != Some(raw.as_slice()) {
                    return Err(Error::Storage);
                }
            } else {
                let mut file = OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&backup)
                    .map_err(|_| Error::Storage)?;
                file.write_all(raw)
                    .and_then(|_| file.sync_all())
                    .map_err(|_| Error::Storage)?;
            }
        }
        let mut staged = tempfile::NamedTempFile::new_in(parent).map_err(|_| Error::Storage)?;
        staged
            .write_all(&output)
            .and_then(|_| staged.as_file().sync_all())
            .map_err(|_| Error::Storage)?;
        // Check again immediately before the atomic replacement while retaining the store lock.
        if read_file(&self.path)?
            .as_ref()
            .map(|r| digest(r))
            .as_deref()
            != expected
        {
            return Err(Error::Changed);
        }
        #[cfg(windows)]
        {
            // MoveFileEx cannot replace an open source; std rename supports retained custody.
            let (held_stage, stage_path) = staged.keep().map_err(|_| Error::Storage)?;
            fs::rename(&stage_path, &self.path).map_err(|_| Error::Storage)?;
            drop(held_stage);
        }
        #[cfg(not(windows))]
        staged.persist(&self.path).map_err(|_| Error::Storage)?;
        Ok(Snapshot {
            revision: Some(digest(&output)),
            accounts: document.accounts.iter().map(Stored::summary).collect(),
        })
    }

    pub fn add(&self, expected: Option<&str>, new: NewAccount) -> Result<Snapshot, Error> {
        validate_input(&new.account, &new.password).map_err(|_| Error::Invalid)?;
        if new.note.len() > 2048 || new.binding.as_ref().is_some_and(|b| !b.valid()) {
            return Err(Error::Invalid);
        }
        self.update(expected, move |document| {
            if document
                .accounts
                .iter()
                .any(|r| r.account == new.account && r.channel == new.channel)
            {
                return Err(Error::Duplicate);
            }
            let password_protected =
                credentials::protect(new.password.as_bytes()).map_err(|_| Error::Credential)?;
            document.accounts.push(Stored {
                id: uuid::Uuid::new_v4().to_string(),
                account: new.account,
                channel: new.channel,
                note: new.note,
                enabled: new.enabled,
                primary_role: new.binding,
                password_protected,
                has_password: true,
                extra_protected: None,
            });
            Ok(())
        })
    }

    pub fn edit(
        &self,
        expected: Option<&str>,
        id: &str,
        edit: EditAccount,
    ) -> Result<Snapshot, Error> {
        if edit.note.len() > 2048 || !valid_account(&edit.account) {
            return Err(Error::Invalid);
        }
        self.update(expected, move |document| {
            if document
                .accounts
                .iter()
                .any(|r| r.id != id && r.account == edit.account && r.channel == edit.channel)
            {
                return Err(Error::Duplicate);
            }
            let row = document
                .accounts
                .iter_mut()
                .find(|r| r.id == id)
                .ok_or(Error::Missing)?;
            let identity_changed = row.account != edit.account || row.channel != edit.channel;
            if identity_changed && edit.password.is_none() {
                return Err(Error::Credential);
            }
            if let Some(password) = edit.password {
                validate_input(&edit.account, &password).map_err(|_| Error::Invalid)?;
                row.password_protected =
                    credentials::protect(password.as_bytes()).map_err(|_| Error::Credential)?;
                row.has_password = true;
            }
            if identity_changed || edit.clear_binding {
                row.primary_role = None;
            }
            row.account = edit.account;
            row.channel = edit.channel;
            row.note = edit.note;
            row.enabled = edit.enabled;
            Ok(())
        })
    }

    pub fn remove(&self, expected: Option<&str>, id: &str) -> Result<Snapshot, Error> {
        self.update(expected, |document| {
            let index = document
                .accounts
                .iter()
                .position(|r| r.id == id)
                .ok_or(Error::Missing)?;
            document.accounts.remove(index);
            Ok(())
        })
    }

    pub fn remove_selected(&self, expected: Option<&str>, ids: &[String]) -> Result<Snapshot, Error> {
        if ids.is_empty() || ids.len() > MAX_ACCOUNTS {
            return Err(Error::Invalid);
        }
        let mut selected = HashSet::with_capacity(ids.len());
        if ids.iter().any(|id| id.len() > 128 || uuid::Uuid::parse_str(id).is_err() || !selected.insert(id.as_str())) {
            return Err(Error::Invalid);
        }
        self.update(expected, |document| {
            let found = document.accounts.iter().filter(|row| selected.contains(row.id.as_str())).count();
            if found != selected.len() {
                return Err(Error::Missing);
            }
            document.accounts.retain(|row| !selected.contains(row.id.as_str()));
            Ok(())
        })
    }

    pub fn bind(
        &self,
        expected: Option<&str>,
        id: &str,
        account: &str,
        channel: Channel,
        binding: Binding,
    ) -> Result<Snapshot, Error> {
        if !binding.valid() {
            return Err(Error::Invalid);
        }
        self.update(expected, |document| {
            let row = document
                .accounts
                .iter_mut()
                .find(|r| r.id == id)
                .ok_or(Error::Missing)?;
            if row.account != account || row.channel != channel {
                return Err(Error::Changed);
            }
            row.primary_role = Some(binding);
            Ok(())
        })
    }

    pub fn login(&self, id: &str) -> Result<LoginAccount, Error> {
        let raw = read_file(&self.path)?;
        let document = document(raw.as_deref().map(Vec::as_slice))?;
        let row = document
            .accounts
            .into_iter()
            .find(|r| r.id == id)
            .ok_or(Error::Missing)?;
        let bytes =
            credentials::unprotect(&row.password_protected).map_err(|_| Error::Credential)?;
        let password = Zeroizing::new(
            std::str::from_utf8(&bytes)
                .map_err(|_| Error::Credential)?
                .to_owned(),
        );
        validate_input(&row.account, &password).map_err(|_| Error::Credential)?;
        Ok(LoginAccount {
            account: Zeroizing::new(row.account),
            password,
            channel: row.channel,
            binding: row.primary_role,
        })
    }

    /// Resolve every selection from one revision before any batch connection starts.
    pub fn batch_login(
        &self,
        expected: Option<&str>,
        ids: &[String],
    ) -> Result<Vec<(Summary, LoginAccount)>, Error> {
        self.resolve_batch(&self.path, expected, ids)
            .map(|(_, accounts)| accounts)
    }

    /// Retain the original account-library selection through queueing and login.
    pub fn select_batch(
        &self,
        expected: Option<&str>,
        ids: &[String],
    ) -> Result<BatchSelection, Error> {
        BatchSelection::select(self, expected, ids)
    }

    fn resolve_batch(
        &self,
        path: &Path,
        expected: Option<&str>,
        ids: &[String],
    ) -> Result<(Option<String>, Vec<(Summary, LoginAccount)>), Error> {
        let (revision,selected,_summaries)=self.resolve_batch_with_summaries(path,expected,ids)?;
        Ok((revision,selected))
    }

    // All summaries come from the same validated bytes as the selected logins.
    // They are exclusion data only; passwords are decrypted only for selected ids.
    fn resolve_batch_with_summaries(
        &self,
        path: &Path,
        expected: Option<&str>,
        ids: &[String],
    ) -> Result<(Option<String>, Vec<(Summary, LoginAccount)>, Vec<Summary>), Error> {
        self.resolve_selection(path, expected, ids, true)
    }

    fn resolve_selection(
        &self,
        path: &Path,
        expected: Option<&str>,
        ids: &[String],
        require_binding: bool,
    ) -> Result<(Option<String>, Vec<(Summary, LoginAccount)>, Vec<Summary>), Error> {
        if ids.is_empty() || ids.len() > MAX_ACCOUNTS {
            return Err(Error::Invalid);
        }
        let raw = read_file(path)?;
        let revision = raw.as_ref().map(|r| digest(r));
        if revision.as_deref() != expected {
            return Err(Error::Changed);
        }
        let document = document(raw.as_deref().map(Vec::as_slice))?;
        let mut selected = HashSet::new();
        let mut roles = HashSet::new();
        let mut names = HashSet::new();
        let mut output = Vec::new();
        for id in ids {
            if !selected.insert(id) {
                return Err(Error::Invalid);
            }
            let row = document
                .accounts
                .iter()
                .find(|row| &row.id == id)
                .ok_or(Error::Missing)?;
            if !row.enabled || !row.has_password {
                return Err(Error::Invalid);
            }
            if require_binding {
                let binding = row.primary_role.as_ref().ok_or(Error::Invalid)?;
                if !roles.insert((binding.rid, binding.server_id.as_str())) {
                    return Err(Error::Invalid);
                }
            } else if !names.insert(row.account.as_str()) {
                return Err(Error::Invalid);
            }
            let bytes =
                credentials::unprotect(&row.password_protected).map_err(|_| Error::Credential)?;
            let password = Zeroizing::new(
                std::str::from_utf8(&bytes)
                    .map_err(|_| Error::Credential)?
                    .to_owned(),
            );
            validate_input(&row.account, &password).map_err(|_| Error::Credential)?;
            output.push((
                row.summary(),
                LoginAccount {
                    account: Zeroizing::new(row.account.clone()),
                    password,
                    channel: row.channel,
                    binding: row.primary_role.clone(),
                },
            ));
        }
        let summaries=document.accounts.iter().map(|row|row.summary()).collect();
        Ok((revision, output, summaries))
    }

    pub fn import_legacy(&self, expected: Option<&str>, source: &Path) -> Result<Snapshot, Error> {
        self.import_legacy_with_channel(expected,source,Channel::Gjx)
    }
    /// Match the original account dialog: only rows without a channel use the
    /// user's import choice; explicit channels and existing bindings stay held.
    pub fn import_legacy_with_channel(&self,expected:Option<&str>,source:&Path,default_channel:Channel)->Result<Snapshot,Error>{
        let planned = self.prepare_legacy_import(expected, source, default_channel)?;
        self.commit_legacy_import(planned, &[]).map(|receipt| receipt.snapshot)
    }

    /// Import one immutable snapshot from a platform document picker. Native
    /// protected credentials move only through the encrypted migration package.
    pub fn import_portable_legacy(
        &self,
        expected: Option<&str>,
        raw: &[u8],
        filename: &str,
        default_channel: Channel,
    ) -> Result<Snapshot, Error> {
        let planned = self.prepare_portable_legacy_import(expected, raw, filename, default_channel)?;
        self.commit_legacy_import(planned, &[]).map(|receipt| receipt.snapshot)
    }
}

pub(crate) fn legacy_channel(value: Option<&Value>, default_channel: Channel) -> Result<Channel, Error> {
    let text = match value {
        None | Some(Value::Null) => return Ok(default_channel),
        Some(Value::String(s)) if s.is_empty() => return Ok(default_channel),
        Some(Value::String(s)) => s.as_str(),
        _ => return Err(Error::Invalid),
    };
    let canonical = match text.trim().to_lowercase().as_str() {
        "gjx" | "p18" | "plus18" | "女神转生" | "女神轉生" | "nvshen" => Channel::Gjx,
        "h365" | "h365game" | "绝区女神" | "絕區女神" | "juequ" => Channel::H365,
        "lsj" | "老司机" => Channel::Lsj,
        "jgg" | "op18" | "op-18" => Channel::Jgg,
        "gk" => Channel::Gk,
        "erolabs" => Channel::Erolabs,
        "jsgame" | "joysgames" => Channel::Jsgame,
        "g18" => Channel::G18,
        "xigu" | "西瓜" | "溪谷" | "女神魅之章" => Channel::Xigu,
        _ => return Err(Error::Invalid),
    };
    Ok(canonical)
}

fn legacy_objects(raw:&[u8])->Result<Vec<Map<String,Value>>,Error>{
    legacy_objects_with_map_note(raw, None)
}

fn legacy_objects_with_map_note(
    raw: &[u8],
    filename: Option<&str>,
) -> Result<Vec<Map<String, Value>>, Error> {
    if raw.len() > LEGACY_ACCOUNT_IMPORT_MAX_BYTES {
        return Err(Error::Invalid);
    }
    let value=crate::settings::strict_json_value(raw).map_err(|_|Error::Invalid)?;
    legacy_value_objects(value, filename)
}

fn legacy_value_objects(
    value: Value, map_note: Option<&str>,
) -> Result<Vec<Map<String, Value>>, Error> {
    let rows: Vec<Map<String, Value>> = match value {
        Value::Array(rows) => rows
            .into_iter()
            .map(|row| match row {
                Value::Object(row) => Ok(row),
                _ => Err(Error::Invalid),
            })
            .collect::<Result<_, _>>()?,
        Value::Object(rows) if rows.values().all(Value::is_string) => rows
            .into_iter()
            .map(|(account, password)| {
                let mut row = Map::from_iter([
                    ("account".into(), Value::String(account)),
                    ("password".into(), password),
                ]);
                if let Some(name) = map_note {
                    row.insert("note".into(), Value::String(name.to_owned()));
                }
                row
            })
            .collect(),
        _ => return Err(Error::Invalid),
    };
    if rows.len() > MAX_ACCOUNTS {
        return Err(Error::Invalid);
    }
    Ok(rows)
}
fn legacy_password(row:&mut Map<String,Value>)->Result<Zeroizing<String>,Error>{
    let plain=match row.remove("password") {
        None=>Zeroizing::new(String::new()),
        Some(Value::String(s))=>Zeroizing::new(s),
        _=>return Err(Error::Invalid),
    };
    match row.remove("password_protected") {
        None=>Ok(plain),
        Some(Value::String(encoded)) if plain.is_empty()=>{
            let bytes=credentials::unprotect(&encoded).map_err(|_|Error::Credential)?;
            Ok(Zeroizing::new(std::str::from_utf8(&bytes).map_err(|_|Error::Credential)?.to_owned()))
        }
        _=>Err(Error::Invalid),
    }
}
fn legacy_rows(mut rows: Vec<Map<String, Value>>, default_channel: Channel) -> Result<Vec<Stored>, Error> {
    let mut output = Vec::with_capacity(rows.len());
    for row in &mut rows {
        let original = Zeroizing::new(serde_json::to_vec(row).map_err(|_| Error::Invalid)?);
        let account = row
            .remove("account")
            .and_then(|v| v.as_str().map(str::to_owned))
            .filter(|s| valid_account(s))
            .ok_or(Error::Invalid)?;
        let channel = legacy_channel(row.get("channel"),default_channel)?;
        row.remove("channel");
        let password = legacy_password(row)?;
        if !password.is_empty() {
            validate_input(&account, &password).map_err(|_| Error::Invalid)?;
        }
        let note = match row.remove("note") {
            None => String::new(),
            Some(Value::String(note)) if note.len() <= 2048 => note,
            _ => return Err(Error::Invalid),
        };
        let enabled = match row.remove("enabled") {
            None => true,
            Some(Value::Bool(v)) => v,
            _ => return Err(Error::Invalid),
        };
        let primary_role = match row.remove("primary_role") {
            None | Some(Value::Null) => None,
            Some(Value::Object(mut role)) => {
                let rid = role
                    .remove("rid")
                    .and_then(|v| v.as_u64())
                    .and_then(|n| u32::try_from(n).ok())
                    .ok_or(Error::Invalid)?;
                let server_id = role
                    .remove("srv_id")
                    .and_then(|v| v.as_str().map(str::to_owned))
                    .ok_or(Error::Invalid)?;
                let name = role
                    .remove("name")
                    .and_then(|v| v.as_str().map(str::to_owned))
                    .ok_or(Error::Invalid)?;
                let binding = Binding {
                    rid,
                    server_id,
                    name,
                };
                if !binding.valid() {
                    return Err(Error::Invalid);
                }
                Some(binding)
            }
            _ => return Err(Error::Invalid),
        };
        output.push(Stored {
            id: uuid::Uuid::new_v4().to_string(),
            account,
            channel,
            note,
            enabled,
            primary_role,
            password_protected: credentials::protect(password.as_bytes())
                .map_err(|_| Error::Credential)?,
            has_password: !password.is_empty(),
            extra_protected: Some(credentials::protect(&original).map_err(|_| Error::Credential)?),
        });
    }
    Ok(output)
}

pub(crate) struct DiagnosticCredentialContext {
    files:Vec<(PathBuf,Option<String>)>,
    unreadable_archived_credential:bool,
}
impl DiagnosticCredentialContext {
    pub(crate) fn has_unreadable_archived_credential(&self)->bool{self.unreadable_archived_credential}
    pub(crate) fn current(&self)->Result<(),Error>{
        for (path,expected) in &self.files {
            if &read_file(path)?.as_deref().map(|v|digest(v))!=expected{return Err(Error::Changed);}
        }
        Ok(())
    }
}
fn visit_native_credentials(
    raw: Option<&[u8]>,
    read_archived_password: bool,
    mut visit: impl FnMut(&str) -> Result<(), Error>,
) -> Result<bool, Error> {
    let mut unreadable_archived_credential=false;
    for row in document(raw)?.accounts {
        let raw = credentials::unprotect(&row.password_protected).map_err(|_| Error::Credential)?;
        let password = std::str::from_utf8(&raw).map_err(|_| Error::Credential)?;
        if row.has_password == password.is_empty() {
            return Err(Error::Invalid);
        }
        if !password.is_empty() {
            validate_input(&row.account, password).map_err(|_| Error::Invalid)?;
            visit(password)?;
        }
        // Native password edits keep the original sealed imports intact.
        if let Some(extra) = row.extra_protected {
            let raw = credentials::unprotect(&extra).map_err(|_| Error::Credential)?;
            let Value::Object(mut original) =
                crate::settings::strict_config_object(&raw).map_err(|_| Error::Invalid)?
            else {
                return Err(Error::Invalid);
            };
            // After device transfer the sealed archive may still contain an
            // inner legacy password that only the old device can decrypt.
            if read_archived_password {
                match legacy_password(&mut original) {
                    Ok(previous) if !previous.is_empty() => visit(&previous)?,
                    Ok(_) => {}
                    Err(Error::Credential) => unreadable_archived_credential = true,
                    Err(error) => return Err(error),
                }
            }
        }
    }
    Ok(unreadable_archived_credential)
}
impl Store {
    /// Check saved bindings and credential decoding without returning account content.
    pub(crate) fn probe_update(&self) -> Result<Option<String>, Error> {
        let raw = read_file(&self.path)?;
        visit_native_credentials(raw.as_deref().map(Vec::as_slice), false, |_| Ok(()))?;
        Ok(raw.as_ref().map(|raw| digest(raw)))
    }

    pub(crate) fn diagnostic_credentials(&self,legacy:Option<&Path>,mut add:impl FnMut(&str)->Result<(),Error>)
        ->Result<DiagnosticCredentialContext,Error>{
        let native=read_file(&self.path)?;
        let mut files=vec![(self.path.clone(),native.as_deref().map(|v|digest(v)))];
        let unreadable_archived_credential=
            visit_native_credentials(native.as_deref().map(Vec::as_slice), true, &mut add)?;
        if let Some(source)=legacy {
            no_redirect(source)?;
            if !fs::metadata(source).map_err(|_|Error::Storage)?.is_dir(){return Err(Error::Storage);}
            let path=source.join("accounts_saved.json");
            let raw=read_file(&path)?;
            files.push((path,raw.as_deref().map(|v|digest(v))));
            if let Some(raw)=raw {
                for mut row in legacy_objects(&raw)? {
                    let password=legacy_password(&mut row)?;
                    if !password.is_empty(){add(&password)?;}
                }
            }
        }
        let context=DiagnosticCredentialContext{files,unreadable_archived_credential};context.current()?;Ok(context)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn batch_resolves_a_single_revision_and_never_falls_back_to_unbound_roles() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path().join("accounts.json"));
        let mut first =
            NewAccount::temporary("fixture-one".into(), "password-one".into(), Channel::Gjx);
        first.binding = Some(Binding {
            rid: 1,
            server_id: "ns_300".into(),
            name: "Fixture One".into(),
        });
        let saved = store.add(None, first).unwrap();
        let first_id = saved.accounts[0].id.clone();
        let batch = store
            .batch_login(saved.revision.as_deref(), std::slice::from_ref(&first_id))
            .unwrap();
        assert_eq!(batch[0].1.password.as_str(), "password-one");
        assert_eq!(batch[0].1.binding.as_ref().unwrap().rid, 1);
        let second =
            NewAccount::temporary("fixture-two".into(), "password-two".into(), Channel::H365);
        let changed = store.add(saved.revision.as_deref(), second).unwrap();
        let second_id = changed.accounts[1].id.clone();
        assert!(store
            .batch_login(saved.revision.as_deref(), std::slice::from_ref(&first_id))
            .is_err());
        for ids in [
            vec![],
            vec![first_id.clone(), first_id.clone()],
            vec![second_id],
            vec!["missing".into()],
        ] {
            assert!(store
                .batch_login(changed.revision.as_deref(), &ids)
                .is_err());
        }
        let before = std::fs::read(dir.path().join("accounts.json")).unwrap();
        let good = store
            .batch_login(changed.revision.as_deref(), &[first_id])
            .unwrap();
        assert_eq!(good.len(), 1);
        assert_eq!(
            std::fs::read(dir.path().join("accounts.json")).unwrap(),
            before
        );
    }
    fn store(folder: &tempfile::TempDir) -> Store {
        Store::new(folder.path().join("accounts.json"))
    }
    fn new() -> NewAccount {
        NewAccount::temporary(
            "fixture-account".into(),
            "fixture-secret".into(),
            Channel::Gjx,
        )
    }

    #[cfg(windows)]
    #[test]
    fn updater_account_probe_reopens_bindings_and_checks_encrypted_passwords() {
        let folder = tempfile::tempdir().unwrap();
        let store = store(&folder);
        assert_eq!(store.probe_update().unwrap(), None);
        assert!(!store.path.exists());

        let mut input = new();
        input.binding = Some(Binding {
            rid: 7,
            server_id: "ns_300".into(),
            name: "Fixture".into(),
        });
        let saved = store.add(None, input).unwrap();
        let original = fs::read(&store.path).unwrap();
        assert_eq!(store.probe_update().unwrap(), saved.revision);
        assert_eq!(store.snapshot().unwrap().accounts, saved.accounts);
        assert_eq!(fs::read(&store.path).unwrap(), original);

        let mut document: Value = serde_json::from_slice(&original).unwrap();
        document["accounts"][0]["extraProtected"] = Value::String(credentials::protect(
            br#"{"account":"fixture-account","password_protected":"dpapi-user-v1:AA=="}"#,
        ).unwrap());
        let transferred = serde_json::to_vec(&document).unwrap();
        fs::write(&store.path, &transferred).unwrap();
        assert_eq!(store.probe_update().unwrap(), Some(digest(&transferred)));
        assert_eq!(fs::read(&store.path).unwrap(), transferred);

        document["accounts"][0]["passwordProtected"] = Value::String("dpapi-user-v1:AA==".into());
        let bad_password = serde_json::to_vec(&document).unwrap();
        fs::write(&store.path, &bad_password).unwrap();
        assert_eq!(store.snapshot().unwrap().accounts, saved.accounts);
        assert_eq!(store.probe_update().unwrap_err(), Error::Credential);
        assert_eq!(fs::read(&store.path).unwrap(), bad_password);
    }

    #[cfg(windows)]
    #[test]
    fn account127_bulk_remove_matches_legacy_and_preserves_survivor_bytes() {
        let reference = std::env::var_os("NVSHEN_ACCOUNT127_REFERENCE").map(PathBuf::from);
        let folder = tempfile::tempdir().unwrap();
        let store = store(&folder);
        let initial = if let Some(reference) = &reference {
            store.import_legacy(None, &reference.join("before.json")).unwrap()
        } else {
            let a = store.add(None, new()).unwrap();
            let mut b = NewAccount::temporary("fixture-account".into(), "fixture-other".into(), Channel::H365);
            b.binding = Some(Binding { rid: 7, server_id: "ns_300".into(), name: "Fixture".into() });
            b.enabled = false;
            let b = store.add(a.revision.as_deref(), b).unwrap();
            store.add(b.revision.as_deref(), NewAccount::temporary("fixture-third".into(), "fixture-third-secret".into(), Channel::Gjx)).unwrap()
        };
        assert_eq!(initial.accounts.len(), 3);
        let ledger = folder.path().join("diamond_spending.sqlite3");
        let conn = rusqlite::Connection::open(&ledger).unwrap();
        conn.execute_batch("PRAGMA user_version=73").unwrap();
        drop(conn);
        let ledger_bytes = fs::read(&ledger).unwrap();
        let history = folder.path().join("run-history-v1.jsonl");
        fs::write(&history, b"retained history\n").unwrap();
        let bytes = fs::read(&store.path).unwrap();
        let original: Value = serde_json::from_slice(&bytes).unwrap();
        let shared = &initial.accounts[1];
        let ids = [initial.accounts[0].id.clone(), initial.accounts[2].id.clone()];
        let absent = uuid::Uuid::new_v4().to_string();
        for (revision, keys, failure) in [
            (None, ids.to_vec(), Error::Changed),
            (initial.revision.as_deref(), vec![], Error::Invalid),
            (initial.revision.as_deref(), vec![ids[0].clone(), ids[0].clone()], Error::Invalid),
            (initial.revision.as_deref(), vec![ids[0].clone(), absent], Error::Missing),
        ] {
            assert_eq!(store.remove_selected(revision, &keys).unwrap_err(), failure);
            assert_eq!(fs::read(&store.path).unwrap(), bytes);
        }
        let after = store.remove_selected(initial.revision.as_deref(), &ids).unwrap();
        assert_eq!(after.accounts.len(), 1);
        assert_eq!(after.accounts[0].id, shared.id);
        assert_ne!(after.revision, initial.revision);
        let new_bytes = fs::read(&store.path).unwrap();
        let updated: Value = serde_json::from_slice(&new_bytes).unwrap();
        assert_eq!(updated["accounts"], serde_json::json!([original["accounts"][1]]));
        if let Some(reference) = &reference {
            let expected = Store::new(folder.path().join("expected.json"))
                .import_legacy(None, &reference.join("after.json")).unwrap();
            assert_eq!(expected.accounts.len(), 1);
            let (want, actual) = (&expected.accounts[0], &after.accounts[0]);
            assert_eq!((&actual.account, actual.channel, &actual.note, actual.enabled, &actual.primary_role),
                (&want.account, want.channel, &want.note, want.enabled, &want.primary_role));
        }
        assert_eq!(fs::read(ledger).unwrap(), ledger_bytes);
        assert_eq!(fs::read(history).unwrap(), b"retained history\n");
        assert_eq!(Store::new(store.path.clone()).snapshot().unwrap().revision, after.revision);
    }

    #[test]
    fn listing_missing_store_creates_nothing_and_corrupt_store_is_not_reset() {
        let folder = tempfile::tempdir().unwrap();
        let store = store(&folder);
        assert!(store.snapshot().unwrap().accounts.is_empty());
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 0);
        fs::write(&store.path, b"corrupt").unwrap();
        assert!(matches!(store.snapshot(), Err(Error::Invalid)));
        assert_eq!(store.add(None, new()).unwrap_err(), Error::Changed);
        assert_eq!(fs::read(&store.path).unwrap(), b"corrupt");
    }

    #[cfg(windows)]
    #[test]
    fn explicit_save_persists_encrypted_password_and_survives_restart() {
        let folder = tempfile::tempdir().unwrap();
        let store = store(&folder);
        let snapshot = store.add(None, new()).unwrap();
        let id = snapshot.accounts[0].id.clone();
        assert!(!String::from_utf8(fs::read(&store.path).unwrap())
            .unwrap()
            .contains("fixture-secret"));
        assert!(!serde_json::to_string(&snapshot)
            .unwrap()
            .contains("passwordProtected"));
        assert_eq!(
            Store::new(store.path.clone())
                .login(&id)
                .unwrap()
                .password
                .as_str(),
            "fixture-secret"
        );
        let next = store
            .edit(
                snapshot.revision.as_deref(),
                &id,
                EditAccount {
                    account: "fixture-account".into(),
                    channel: Channel::Gjx,
                    note: "note".into(),
                    enabled: false,
                    password: None,
                    clear_binding: false,
                },
            )
            .unwrap();
        assert!(!next.accounts[0].enabled);
        assert_eq!(
            store.login(&id).unwrap().password.as_str(),
            "fixture-secret"
        );
        assert!(fs::read_dir(folder.path()).unwrap().any(|e| e
            .unwrap()
            .path()
            .extension()
            .is_some_and(|s| s == "recovery")));
    }

    #[cfg(windows)]
    #[test]
    fn stale_revision_duplicate_and_external_lock_do_not_change_store() {
        let folder = tempfile::tempdir().unwrap();
        let store = store(&folder);
        let snapshot = store.add(None, new()).unwrap();
        let before = fs::read(&store.path).unwrap();
        assert_eq!(store.add(None, new()).unwrap_err(), Error::Changed);
        assert_eq!(
            store.add(snapshot.revision.as_deref(), new()).unwrap_err(),
            Error::Duplicate
        );
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .open(store.path.with_extension("lock"))
            .unwrap();
        lock.lock_exclusive().unwrap();
        assert_eq!(
            store
                .remove(snapshot.revision.as_deref(), &snapshot.accounts[0].id)
                .unwrap_err(),
            Error::Busy
        );
        assert_eq!(fs::read(&store.path).unwrap(), before);
    }

    #[cfg(windows)]
    #[test]
    fn account131_desktop_flat_map_uses_only_the_basename_and_never_replaces_an_existing_note() {
        let directory = tempfile::tempdir().unwrap();
        let store = Store::new(directory.path().join("accounts-v1.json"));
        let source = directory.path().join("from legacy.json");
        let raw = br#"{"flat-fixture":"temporary-test-password"}"#;
        fs::write(&source, raw).unwrap();
        let result = store.import_legacy_with_channel(None, &source, Channel::Lsj).unwrap();
        let [row] = result.accounts.as_slice() else { panic!("expected one imported account") };
        assert_eq!(row.channel, Channel::Lsj);
        assert_eq!(row.note, "from legacy.json");
        assert!(row.primary_role.is_none());
        assert_eq!(fs::read(&source).unwrap(), raw);

        let another = directory.path().join("another name.json");
        fs::write(&another, br#"{"flat-fixture":"different-test-password"}"#).unwrap();
        let again = store.import_legacy_with_channel(result.revision.as_deref(), &another, Channel::Lsj).unwrap();
        assert_eq!(again.accounts, result.accounts);
        assert_eq!(&*store.login(&row.id).unwrap().password, "temporary-test-password");
    }

    #[test]
    fn imports_bom_protected_and_plain_legacy_without_overwriting_source_or_existing() {
        let folder = tempfile::tempdir().unwrap();
        let store = store(&folder);
        let source = folder.path().join("legacy.json");
        let protected = credentials::protect(b"fixture-other").unwrap();
        let value = serde_json::json!([{"account":"fixture-account","password":"fixture-secret","channel":"plus18","primary_role":{"rid":7,"srv_id":"ns_300","name":"Fixture"},"unknown":{"password":"extra-secret"}},
            {"account":"fixture-account","password_protected":protected,"channel":"h365","enabled":false}]);
        let mut raw = vec![0xef, 0xbb, 0xbf];
        raw.extend(serde_json::to_vec(&value).unwrap());
        fs::write(&source, &raw).unwrap();
        let snapshot = store.import_legacy(None, &source).unwrap();
        assert_eq!(snapshot.accounts.len(), 2);
        assert_eq!(fs::read(&source).unwrap(), raw);
        let on_disk = String::from_utf8(fs::read(&store.path).unwrap()).unwrap();
        for secret in ["fixture-secret", "fixture-other", "extra-secret"] {
            assert!(!on_disk.contains(secret));
        }
        let first = &snapshot.accounts[0];
        assert_eq!(
            store.login(&first.id).unwrap().password.as_str(),
            "fixture-secret"
        );
        let binding = first.primary_role.as_ref().unwrap();
        assert_eq!(binding.server_id, "ns_300");
        let again = store
            .import_legacy(snapshot.revision.as_deref(), &source)
            .unwrap();
        assert_eq!(again.accounts.len(), 2);
        assert_eq!(again.accounts[0].id, first.id);
    }

    #[cfg(windows)]
    #[test]
    fn invalid_or_duplicate_import_is_all_or_nothing_and_does_not_claim_secrets() {
        let folder = tempfile::tempdir().unwrap();
        let store = store(&folder);
        let source = folder.path().join("legacy.json");
        for value in [
            serde_json::json!([{"account":"fixture","password":"secret","channel":"bad"}]),
            serde_json::json!([{"account":"fixture","password":"secret"},{"account":"fixture","password":"other"}]),
            serde_json::json!([{"account":"fixture","password":"secret","password_protected":"dpapi-user-v1:!"}]),
        ] {
            fs::write(&source, serde_json::to_vec(&value).unwrap()).unwrap();
            assert!(store.import_legacy(None, &source).is_err());
            assert!(!store.path.exists());
        }
    }

    #[cfg(windows)]
    #[test]
    fn identity_changes_require_new_password_and_clear_only_the_saved_binding() {
        let folder = tempfile::tempdir().unwrap();
        let store = store(&folder);
        let mut input = new();
        input.binding = Some(Binding {
            rid: 7,
            server_id: "ns_300".into(),
            name: "Fixture".into(),
        });
        let snapshot = store.add(None, input).unwrap();
        let id = &snapshot.accounts[0].id;
        let before = fs::read(&store.path).unwrap();
        let edit = |password| EditAccount {
            account: "renamed-fixture".into(),
            channel: Channel::H365,
            note: "edited".into(),
            enabled: true,
            password,
            clear_binding: false,
        };
        assert_eq!(
            store
                .edit(snapshot.revision.as_deref(), id, edit(None))
                .unwrap_err(),
            Error::Credential
        );
        assert_eq!(fs::read(&store.path).unwrap(), before);
        let saved = store
            .edit(
                snapshot.revision.as_deref(),
                id,
                edit(Some(Zeroizing::new("replacement-secret".into()))),
            )
            .unwrap();
        assert!(saved.accounts[0].primary_role.is_none());
        assert_eq!(&saved.accounts[0].id, id);
        let login = store.login(id).unwrap();
        assert_eq!(login.channel, Channel::H365);
        assert_eq!(login.password.as_str(), "replacement-secret");
    }

    #[cfg(windows)]
    #[test]
    fn binding_cannot_cross_accounts_or_channels_and_remove_keeps_recovery() {
        let folder = tempfile::tempdir().unwrap();
        let store = store(&folder);
        let snapshot = store.add(None, new()).unwrap();
        let id = &snapshot.accounts[0].id;
        let binding = Binding {
            rid: 7,
            server_id: "ns_300".into(),
            name: "Fixture".into(),
        };
        for (account, channel) in [("other", Channel::Gjx), ("fixture-account", Channel::H365)] {
            assert_eq!(
                store
                    .bind(
                        snapshot.revision.as_deref(),
                        id,
                        account,
                        channel,
                        binding.clone()
                    )
                    .unwrap_err(),
                Error::Changed
            );
        }
        let bound = store
            .bind(
                snapshot.revision.as_deref(),
                id,
                "fixture-account",
                Channel::Gjx,
                binding.clone(),
            )
            .unwrap();
        assert_eq!(bound.accounts[0].primary_role, Some(binding));
        let removed = store.remove(bound.revision.as_deref(), id).unwrap();
        assert!(removed.accounts.is_empty());
        assert!(matches!(store.login(id), Err(Error::Missing)));
        assert!(fs::read_dir(folder.path()).unwrap().any(|entry| entry
            .unwrap()
            .path()
            .extension()
            .is_some_and(|s| s == "recovery")));
    }

    #[cfg(windows)]
    #[test]
    fn unknown_legacy_fields_are_preserved_encrypted_and_bad_password_is_not_empty() {
        let folder = tempfile::tempdir().unwrap();
        let store = store(&folder);
        let source = folder.path().join("legacy.json");
        let original = serde_json::json!({"account":"fixture-account","channel":"gjx","password":"fixture-secret","newField":{"nested":"private-extra"},"primary_role":{"rid":7,"srv_id":"ns_300","name":"Fixture","future":"preserved"}});
        fs::write(
            &source,
            serde_json::to_vec(&vec![original.clone()]).unwrap(),
        )
        .unwrap();
        let snapshot = store.import_legacy(None, &source).unwrap();
        let raw = read_file(&store.path).unwrap().unwrap();
        let doc = document(Some(&raw)).unwrap();
        let recovered =
            credentials::unprotect(doc.accounts[0].extra_protected.as_ref().unwrap()).unwrap();
        assert_eq!(
            serde_json::from_slice::<Value>(&recovered).unwrap(),
            original
        );
        let mut doc = doc;
        doc.accounts[0].password_protected = "dpapi-user-v1:AA==".into();
        let broken = serde_json::to_vec(&doc).unwrap();
        fs::write(&store.path, &broken).unwrap();
        assert!(matches!(
            store.login(&snapshot.accounts[0].id),
            Err(Error::Credential)
        ));
        assert_eq!(fs::read(&store.path).unwrap(), broken);
    }

    #[cfg(windows)]
    #[test]
    fn cross_channel_accounts_are_distinct_and_concurrent_saves_do_not_merge_silently() {
        let folder = tempfile::tempdir().unwrap();
        let store = store(&folder);
        let one = store.add(None, new()).unwrap();
        let mut second = new();
        second.channel = Channel::H365;
        let two = store.add(one.revision.as_deref(), second).unwrap();
        assert_eq!(two.accounts.len(), 2);
        assert_ne!(two.accounts[0].id, two.accounts[1].id);
        let a = store.clone();
        let b = store.clone();
        let rev_a = two.revision.clone();
        let rev_b = rev_a.clone();
        let first = std::thread::spawn(move || {
            a.add(
                rev_a.as_deref(),
                NewAccount::temporary("fixture-a".into(), "secret-a".into(), Channel::Gjx),
            )
            .is_ok()
        });
        let second = std::thread::spawn(move || {
            b.add(
                rev_b.as_deref(),
                NewAccount::temporary("fixture-b".into(), "secret-b".into(), Channel::Gjx),
            )
            .is_ok()
        });
        assert_eq!(
            usize::from(first.join().unwrap()) + usize::from(second.join().unwrap()),
            1
        );
        assert_eq!(store.snapshot().unwrap().accounts.len(), 3);
    }

    #[cfg(windows)]
    #[test]
    fn legacy_account_password_map_imports_without_touching_source() {
        let folder = tempfile::tempdir().unwrap();
        let store = store(&folder);
        let source = folder.path().join("account_list.json");
        let raw = br#"{"fixture-a":"secret-a","fixture-b":"secret-b"}"#;
        fs::write(&source, raw).unwrap();
        let saved = store.import_legacy(None, &source).unwrap();
        assert_eq!(saved.accounts.len(), 2);
        assert_eq!(fs::read(&source).unwrap(), raw);
        for row in saved.accounts {
            assert_eq!(row.channel, Channel::Gjx);
            let login = store.login(&row.id).unwrap();
            assert_eq!(
                login.password.as_str(),
                if row.account == "fixture-a" {
                    "secret-a"
                } else {
                    "secret-b"
                }
            );
        }
    }
}

#[cfg(all(test,windows))]
mod import_channel_tests{
    use super::*;
    #[test]
    fn legacy_import_selected_channel_preserves_explicit_channels_existing_password_binding_and_raw_source(){
        let root=tempfile::tempdir().unwrap();let store=Store::new(root.path().join("accounts.protected"));
        let mut existing=NewAccount::temporary("already".into(),"original-secret".into(),Channel::H365);existing.binding=Some(Binding{rid:7,server_id:"ns_300".into(),name:"Original".into()});
        let saved=store.add(None,existing).unwrap();let original_id=saved.accounts[0].id.clone();
        let source=root.path().join("legacy.json");let raw=serde_json::to_vec(&serde_json::json!([
            {"account":"already","password":"must-not-overwrite"},
            {"account":"implicit","password":"implicit-secret","future":{"off":false,"zero":0}},
            {"account":"explicit","password":"explicit-secret","channel":"gjx"}
        ])).unwrap();fs::write(&source,&raw).unwrap();
        let imported=store.import_legacy_with_channel(saved.revision.as_deref(),&source,Channel::H365).unwrap();assert_eq!(imported.accounts.len(),3);assert_eq!(fs::read(&source).unwrap(),raw);
        let old=imported.accounts.iter().find(|row|row.id==original_id).unwrap();assert_eq!(old.channel,Channel::H365);assert_eq!(old.primary_role.as_ref().unwrap().rid,7);assert_eq!(store.login(&old.id).unwrap().password.as_str(),"original-secret");
        assert_eq!(imported.accounts.iter().find(|row|row.account=="implicit").unwrap().channel,Channel::H365);assert_eq!(imported.accounts.iter().find(|row|row.account=="explicit").unwrap().channel,Channel::Gjx);
        let protected=fs::read(root.path().join("accounts.protected")).unwrap();assert!(!String::from_utf8_lossy(&protected).contains("implicit-secret"));
        let map=root.path().join("account_list.json");let raw=br#"{"map-account":"map-secret"}"#;fs::write(&map,raw).unwrap();let imported=store.import_legacy_with_channel(imported.revision.as_deref(),&map,Channel::Lsj).unwrap();let row=imported.accounts.iter().find(|row|row.account=="map-account").unwrap();assert_eq!(row.channel,Channel::Lsj);assert_eq!(store.login(&row.id).unwrap().password.as_str(),"map-secret");assert_eq!(fs::read(map).unwrap(),raw);
    }
}

#[cfg(test)]
mod legacy_document_tests {
    use super::*;

    #[test]
    fn malformed_oversize_and_device_protected_documents_never_create_store() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("accounts-v1.json");
        let store = Store::new(path.clone());
        for raw in [
            b"not JSON".as_slice(),
            br#"{"fixture":"first","fixture":"second"}"#,
            br#"[{"account":"fixture","password":false}]"#,
            vec![b' '; LEGACY_ACCOUNT_IMPORT_MAX_BYTES + 1].as_slice(),
        ] {
            assert_eq!(store.import_portable_legacy(None, raw, "legacy.json", Channel::Gjx).unwrap_err(), Error::Invalid);
        }
        assert_eq!(
            store.import_portable_legacy(None, br#"{"account":"fixture-password"}"#, "../private.json", Channel::Gjx).unwrap_err(),
            Error::Invalid
        );
        let protected = br#"[{"account":"plaintext","password":"fixture-not-real"},{"account":"protected","password_protected":"dpapi-user-v1:opaque"}]"#;
        assert_eq!(
            store.import_portable_legacy(None, protected, "legacy.json", Channel::Gjx).unwrap_err(),
            Error::LegacyProtected
        );
        assert!(!path.exists());
    }

    #[cfg(windows)]
    #[test]
    fn document_import_preserves_binding_archive_existing_and_uses_selected_default_channel() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("accounts-v1.json");
        let store = Store::new(path.clone());
        let mut existing = NewAccount::temporary("existing".into(), "original-secret".into(), Channel::H365);
        existing.binding = Some(Binding { rid: 3, server_id: "ns_300".into(), name: "Existing".into() });
        let initial = store.add(None, existing).unwrap();
        let old = &initial.accounts[0];
        let mut raw = vec![0xef, 0xbb, 0xbf];
        raw.extend_from_slice(br#"[
            {"account":"existing","password":"ignore-this","note":"ignore","primary_role":{"rid":4,"srv_id":"ns_301","name":"Another"}},
            {"account":"implicit","password":"implicit-secret"},
            {"account":"explicit","password":"explicit-secret","channel":"joysgames","enabled":false,"note":"keep-note","primary_role":{"rid":7,"srv_id":"ns_300","name":"Bound"},"roles":[{"rid":7,"srv_id":"ns_300","name":"Bound","lev":23}],"unknown":{"other":"private-value"}}
        ]"#);
        let imported = store.import_portable_legacy(initial.revision.as_deref(), &raw, "legacy.json", Channel::H365).unwrap();
        assert_eq!(imported.accounts.len(), 3);
        assert_eq!(&imported.accounts[0], old);
        assert_eq!(store.login(&old.id).unwrap().password.as_str(), "original-secret");
        assert_eq!(imported.accounts[1].channel, Channel::H365);
        let bound = &imported.accounts[2];
        assert_eq!(bound.channel, Channel::Jsgame);
        assert_eq!(bound.note, "keep-note");
        assert!(!bound.enabled);
        assert_eq!(
            bound.primary_role,
            Some(Binding { rid: 7, server_id: "ns_300".into(), name: "Bound".into() })
        );
        let role_cache = serde_json::to_value(store.saved_role_cache(imported.revision.as_deref(), &bound.id).unwrap()).unwrap();
        assert_eq!(role_cache["state"], "cached");
        assert_eq!(role_cache["roles"][0]["level"], 23);
        let protected = fs::read(&path).unwrap();
        let disk = std::str::from_utf8(&protected).unwrap();
        for secret in ["original-secret", "implicit-secret", "explicit-secret", "private-value"] {
            assert!(!disk.contains(secret));
        }
        let decoded = document(Some(&protected)).unwrap();
        let explicit = &decoded.accounts[2];
        let password = credentials::unprotect(&explicit.password_protected).unwrap();
        assert_eq!(password.as_slice(), b"explicit-secret");
        let archive = credentials::unprotect(explicit.extra_protected.as_deref().unwrap()).unwrap();
        let raw_archive: Value = serde_json::from_slice(&archive).unwrap();
        assert_eq!(raw_archive["unknown"]["other"], "private-value");

        let flat = br#"{"flat-account":"flat-secret"}"#;
        assert_eq!(
            store.import_portable_legacy(initial.revision.as_deref(), flat, "flat.json", Channel::Lsj).unwrap_err(),
            Error::Changed
        );
        let duplicate = br#"[{"account":"duplicate","password":"one"},{"account":"duplicate","password":"two","channel":"h365"}]"#;
        assert_eq!(
            store.import_portable_legacy(imported.revision.as_deref(), duplicate, "legacy.json", Channel::H365).unwrap_err(),
            Error::Duplicate
        );
        assert_eq!(fs::read(&path).unwrap(), protected);

        let final_view = store.import_portable_legacy(imported.revision.as_deref(), flat, "flat.json", Channel::Lsj).unwrap();
        let flat_row = &final_view.accounts[3];
        assert_eq!(flat_row.channel, Channel::Lsj);
        assert_eq!(flat_row.note, "flat.json");
        assert_eq!(store.login(&flat_row.id).unwrap().password.as_str(), "flat-secret");
        assert_eq!(Store::new(path).snapshot().unwrap().accounts, final_view.accounts);
    }
}
