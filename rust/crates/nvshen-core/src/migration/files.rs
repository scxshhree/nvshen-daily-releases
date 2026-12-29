use super::{hash, invalid, storage, transfer::phase, MAX_FILES, MAX_PACKAGE_BYTES, MAX_EXPANDED_BYTES, MAX_FILE_BYTES};
use crate::activities::discovery;
use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize,Serialize};
use serde_json::Value;
use sha2::{Digest,Sha256};
use std::{collections::BTreeSet,fs::{self,File},io::{Read,Seek,SeekFrom},path::{Path,PathBuf}};
use zeroize::Zeroizing;

#[derive(Clone,Copy,Deserialize,Serialize,PartialEq,Eq)]
#[serde(rename_all="camelCase")]
pub(crate) enum Kind { Raw, Accounts, Settings, Care, CareAnchor, Secret, Portable }
pub(crate) struct Entry { pub(crate) path:String,pub(crate) kind:Kind,pub(crate) raw:Zeroizing<Vec<u8>> }
impl Entry {
    #[cfg(test)]
    pub(crate) fn is_legacy_list(&self) -> bool {
        self.legacy_transfer_file().is_some_and(LegacyTransferFile::is_list)
    }

    pub(super) fn legacy_transfer_file(&self) -> Option<LegacyTransferFile> {
        legacy_transfer_file(&self.path).ok().flatten()
    }

    pub(super) fn omitted_by_older_export(&self, included_lists: bool) -> bool {
        self.path.starts_with("legacy/") && self.legacy_transfer_file().is_some_and(|file|
            file != LegacyTransferFile::ClaimsPublication && (!included_lists || !file.is_list())
        )
    }

    pub(super) fn discovery_key(&self) -> Option<(bool, &str)> {
        activity_discovery_key(&self.path)
    }

    pub(super) fn omitted_by_pre_discovery_export(&self, package_root: bool) -> bool {
        self.discovery_key().is_some_and(|(legacy, _)| legacy || package_root)
    }
}
#[derive(Deserialize,Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Row { path:String,kind:Kind,size:u64,digest:String,
    #[serde(default,deserialize_with="present_codec",skip_serializing_if="Option::is_none")]codec:Option<Encoding>,
    #[serde(default,rename="storedSize",deserialize_with="present_size",skip_serializing_if="Option::is_none")]stored_size:Option<u64>,
}
#[derive(Clone,Copy,Deserialize,Serialize,PartialEq,Eq)]
#[serde(rename_all="lowercase")]
enum Encoding{Raw,Zlib}
// An absent v1 field is distinct from a present null or wrong type.
fn present_codec<'de,D:serde::Deserializer<'de>>(input:D)->Result<Option<Encoding>,D::Error>{Encoding::deserialize(input).map(Some)}
fn present_size<'de,D:serde::Deserializer<'de>>(input:D)->Result<Option<u64>,D::Error>{u64::deserialize(input).map(Some)}
const MAX_EXPANSION_RATIO:usize=4096;
#[derive(Deserialize,Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Manifest {
    pub(crate) schema:u8,pub(crate) id:String,pub(crate) platform:String,
    pub(crate) ancestors:Vec<String>,pub(crate) fingerprint:String,rows:Vec<Row>,
}
pub(crate) struct Captured {
    pub(crate) entries:Vec<Entry>,roots:Vec<(PathBuf,String,bool)>,skip_data_legacy:bool,package_root:bool,databases:Vec<(PathBuf,Connection)>,retained:Vec<(PathBuf,Identity,String,File,bool)>,directories:Vec<(PathBuf,Identity,File)>,
}
#[derive(PartialEq,Eq)]
struct Identity(u64,u64,u64);
#[cfg(windows)]
fn identity(file:&File,allow_readonly_legacy_links:bool)->Result<Identity,String> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{GetFileInformationByHandle,BY_HANDLE_FILE_INFORMATION};
    let mut information=BY_HANDLE_FILE_INFORMATION::default();
    if unsafe{GetFileInformationByHandle(file.as_raw_handle(),&mut information)}==0 {return Err(storage());}
    if information.nNumberOfLinks==0||information.nNumberOfLinks!=1&&!allow_readonly_legacy_links{return Err("迁移原生数据或目标文件包含硬链接，未继续迁移".into());}
    Ok(Identity(information.dwVolumeSerialNumber.into(),(u64::from(information.nFileIndexHigh)<<32)|u64::from(information.nFileIndexLow),information.nNumberOfLinks.into()))
}
#[cfg(unix)]
fn identity(file:&File,allow_readonly_legacy_links:bool)->Result<Identity,String> {
    unix_identity(&file.metadata().map_err(|_|storage())?,allow_readonly_legacy_links)
}
#[cfg(unix)]
fn unix_identity(metadata:&fs::Metadata,allow_readonly_legacy_links:bool)->Result<Identity,String> {
    use std::os::unix::fs::MetadataExt;
    if metadata.is_file()&&(metadata.nlink()==0||metadata.nlink()!=1&&!allow_readonly_legacy_links){return Err("迁移原生数据或目标文件包含硬链接，未继续迁移".into());}
    Ok(Identity(metadata.dev(),metadata.ino(),if metadata.is_file(){metadata.nlink()}else{0}))
}
#[cfg(not(any(unix,windows)))]
fn identity(_file:&File,_allow_readonly_legacy_links:bool)->Result<Identity,String> {Err(storage())}
pub(crate) fn valid_path(path:&str)->bool {
    path.len()<=1024&&!path.is_empty()&&!path.contains(['\\',':','\0'])&&path.split('/').all(|part|{
        !part.is_empty()&&part!="."&&part!=".."&&!part.ends_with(['.',' '])
        &&!part.chars().any(|c|c.is_control())
        && !["CON","PRN","AUX","NUL","COM1","COM2","COM3","COM4","COM5","COM6","COM7","COM8","COM9","LPT1","LPT2","LPT3","LPT4","LPT5","LPT6","LPT7","LPT8","LPT9"].contains(&part.split('.').next().unwrap_or("").to_ascii_uppercase().as_str())
    })
}
fn ignored(name:&str)->bool {
    name=="data-generations"||name=="transfer-active.protected"||name=="transfer-state.protected"||name=="transfer-checkpoint.protected"||name=="transfer-lineage-v1.protected"||name=="transfer-source-hold.protected"
    ||[".transfer.lock","accounts-v1.lock","settings-v1.lock","caretaker.lock",crate::care::runtime_store::OWNER_LOCK].contains(&name)
    ||name=="backups"||name=="session-leases-v1"||name=="session-logs-v1"
    ||name=="legacy-attach-pending-v1.protected"||name.starts_with(".legacy-attach-draft-")
}
/// Only the older Android layout shares its root with OS and WebView storage.
pub fn android_package_data_entry(name: &str) -> bool {
    let leaf = ["-wal", "-shm", "-journal"].into_iter()
        .find_map(|suffix| name.strip_suffix(suffix)).unwrap_or(name);
    matches!(leaf,
        "accounts-v1.json" | "settings-v1.protected" | "free-rewards-v1.sqlite3" |
        "run-history-v1.sqlite3" | "caretaker.protected" | "caretaker-events.sqlite3" |
        "caretaker-journal.protected" | "scheduler-v1.json" | "scheduler-v1.lock" |
        "diamond_spending.sqlite3" | "free_reward_receipts.sqlite3" | "arena_daily_wins.sqlite3" |
        "legacy" | "result_history" | "care_reconciliation" | "activity-discovery.lock" |
        discovery::FOLDER | crate::login::xigu::PROFILE_FILE |
        "gem_claims.lock" | "stargod_equipment_cfg.json" | "settings_restore.pending.json" |
        "dispatch_cfg.json" | "accounts_saved.json" |
        "task_params.json" | "gui_state.json" | "unattended_settings.json" | "daily_presets.json" |
        "task_param_presets.json" | "desktop_settings.json" | "unattended.json" |
        "unattended.lock" | "schedule.json" | "gift_codes.json" | "giftcodes.txt" | "gift_codes.txt"
    ) || ignored(leaf) || LegacyTransferFile::find(leaf).is_some() || leaf.ends_with("_receipts")
}
fn legacy_owned(name:&str)->bool {
    // Login credentials come from the protected native account document/vault,
    // never a second plaintext legacy account list left beside the receipts.
    ["task_params.json","gui_state.json","unattended_settings.json","daily_presets.json",
     "task_param_presets.json","desktop_settings.json","schedule.json","unattended.json","unattended.lock",
     "gift_codes.json","giftcodes.txt","gift_codes.txt"].contains(&name)
        || LegacyTransferFile::find(name).is_some()
        ||name.ends_with(".sqlite3")||name.ends_with(".protected")
}

fn legacy_accounts_leaf(name: &str) -> bool {
    name.eq_ignore_ascii_case("accounts_saved.json")
}

// The two legacy prefixes install to the same physical directory.
fn activity_discovery_key(path: &str) -> Option<(bool, &str)> {
    let (folder, leaf) = path.rsplit_once('/')?;
    let (parent, name) = folder.rsplit_once('/')?;
    if name != discovery::FOLDER || !discovery::is_snapshot_file(leaf) {
        return None;
    }
    match parent {
        "legacy" | "data/legacy" => Some((true, leaf)),
        "data" => Some((false, leaf)),
        _ => None,
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum LegacyTransferFile { Whitelist, Roles, Cadence, Reset, Claims, ClaimsPublication }

impl LegacyTransferFile {
    const NAMES: [(&'static str, Self); 6] = [
        ("whitelist.json", Self::Whitelist), ("all_roles.json", Self::Roles),
        ("activity_cadence.json", Self::Cadence), ("reset_cycles.json", Self::Reset),
        ("gem_claims.json", Self::Claims), ("gem_claims.json.publication-pending.json", Self::ClaimsPublication),
    ];

    fn find(leaf: &str) -> Option<(&'static str, Self)> {
        Self::NAMES.iter().copied().find(|(name, _)| leaf.eq_ignore_ascii_case(name))
    }

    pub(super) fn is_list(self) -> bool {
        matches!(self, Self::Whitelist | Self::Roles)
    }

    pub(super) fn is_cycle_or_claims(self) -> bool {
        matches!(self, Self::Cadence | Self::Reset | Self::Claims)
    }
}

// Both namespaces can install at the same physical legacy path.
fn legacy_transfer_file(path: &str) -> Result<Option<LegacyTransferFile>, String> {
    let Some(prefix) = ["legacy/", "data/legacy/"].into_iter().find(|prefix|
        path.get(..prefix.len()).is_some_and(|head| head.eq_ignore_ascii_case(prefix))
    ) else {
        return Ok(None);
    };
    let leaf = &path[prefix.len()..];
    if let Some((name, file)) = LegacyTransferFile::find(leaf) {
        return if leaf == name && path.starts_with(prefix) { Ok(Some(file)) } else { Err(invalid()) };
    }
    Ok(None)
}

fn role_number(value: &Value) -> bool {
    value.as_u64().is_some_and(|n| u32::try_from(n).is_ok())
        || value.as_str().is_some_and(|n| n.trim().parse::<u32>().is_ok())
}

fn optional_text(value: &Value) -> bool { value.is_null() || value.is_string() }

fn role_id_rule(value: &Value) -> bool {
    match value {
        Value::Array(pair) => pair.len() == 2 && role_number(&pair[0]) && optional_text(&pair[1]),
        Value::Object(row) => row.get("rid").is_some_and(role_number)
            && row.iter().all(|(key, val)| match key.as_str() {
                "rid" => true, "srv_id" => optional_text(val), _ => false,
            }),
        _ => value.is_number() && role_number(value),
    }
}

fn optional_array(value: &Value, check: impl Fn(&Value) -> bool) -> bool {
    value.is_null() || value.as_array().is_some_and(|rows| rows.iter().all(check))
}

fn validate_legacy_transfer_file(path: &str, raw: &[u8]) -> Result<Option<LegacyTransferFile>, String> {
    let Some(file) = legacy_transfer_file(path)? else { return Ok(None); };
    if file == LegacyTransferFile::ClaimsPublication {
        return Err("原宝石认领记录发布待核实，保留原记录并停止迁移".into());
    }
    let bad = || if file.is_list() {
        "迁移白名单或角色名单包含未知字段、凭据或无效数据，未替换原数据".to_owned()
    } else {
        "活动周期、重置目录或宝石认领记录包含凭据或无效数据，未替换原数据".to_owned()
    };
    if raw.len() > 4 * 1024 * 1024 { return Err(bad()); }
    let input = if file.is_list() { raw.strip_prefix(b"\xef\xbb\xbf").unwrap_or(raw) } else { raw };
    let value = crate::settings::strict_config_object(input).map_err(|_| bad())?;
    let fields = value.as_object().ok_or_else(bad)?;
    let valid = match file {
        LegacyTransferFile::Whitelist => fields.iter().all(|(key, val)| match key.as_str() {
            "enabled" | "auto_from_roles" | "allow_robots" => val.is_boolean(),
            "names" | "name_keywords" | "gnames" | "srv_prefixes" => optional_array(val, Value::is_string),
            "rids" => optional_array(val, role_id_rule),
            "_说明" => val.is_string(),
            _ => false,
        }),
        // Account IDs are map keys, not logins to restore. Only role metadata is accepted.
        LegacyTransferFile::Roles => fields.values().all(|group| group.as_object().is_some_and(|group| {
            group.iter().all(|(key, val)| match key.as_str() {
                "channel" => optional_text(val),
                "roles" => optional_array(val, |role| role.as_object().is_some_and(|role| {
                    role.iter().all(|(key, value)| match key.as_str() {
                        "rid" | "lev" => value.is_null() || role_number(value),
                        "name" | "srv" | "srv_id" => optional_text(value),
                        _ => false,
                    })
                })),
                _ => false,
            })
        })),
        LegacyTransferFile::Cadence | LegacyTransferFile::Reset => !contains_credential_field(&value),
        LegacyTransferFile::Claims => !contains_credential_field(&value)
            && fields.iter().all(|(key, row)| {
                let (group, position) = key.split_once('@').unwrap_or(("", key));
                let valid_position = position.split_once(',').is_some_and(|(page, hole)| {
                    page.parse::<u32>().is_ok_and(|page| (1..=5).contains(&page))
                        && hole.parse::<u32>().is_ok_and(|hole| (1..=16).contains(&hole))
                });
                !group.contains(['@', ',']) && valid_position && row.is_object()
                    && row["ts"].as_f64().is_some_and(|ts| ts.is_finite() && ts > 0.0)
                    && ["account", "name", "srv_group"].iter().all(|key| optional_text(&row[*key]))
            }),
        LegacyTransferFile::ClaimsPublication => unreachable!(),
    };
    if !valid { return Err(bad()); }
    Ok(Some(file))
}

fn contains_credential_field(value: &Value) -> bool {
    match value {
        Value::Object(fields) => fields.iter().any(|(key, val)| {
            let key = key.chars().filter(char::is_ascii_alphanumeric).collect::<String>().to_ascii_lowercase();
            matches!(key.as_str(),
                "password" | "passwd" | "pwd" | "passphrase" | "token" | "accesstoken"
                | "refreshtoken" | "logintoken" | "sessiontoken" | "authtoken" | "idtoken"
                | "cookie" | "cookies" | "authorization" | "proxyauthorization" | "credentials"
                | "credential" | "secret" | "apikey" | "clientsecret" | "privatekey"
            ) || contains_credential_field(val)
        }),
        Value::Array(rows) => rows.iter().any(contains_credential_field),
        _ => false,
    }
}

fn leaves(root:&Path,prefix:&str,legacy:bool,skip_root_legacy:bool,package_root:bool)->Result<Vec<(PathBuf,String)>,String> {
    crate::accounts::no_redirect(root).map_err(|_|storage())?;
    if !root.try_exists().map_err(|_|storage())? {return Ok(vec![]);}
    if !root.is_dir(){return Err(storage());}
    fn walk(root:&Path,path:&Path,prefix:&str,legacy:bool,skip_root_legacy:bool,package_root:bool,in_receipts:bool,depth:usize,visited:&mut usize,out:&mut Vec<(PathBuf,String)>)->Result<(),String>{
        if depth>64{return Err(invalid());}
        crate::accounts::no_redirect(path).map_err(|_|storage())?;
        let in_discovery = (legacy || package_root) && path.parent() == Some(root)
            && path.file_name().and_then(|name| name.to_str()) == Some(discovery::FOLDER);
        for child in fs::read_dir(path).map_err(|_|storage())? {
            *visited=visited.checked_add(1).ok_or_else(invalid)?;if *visited>MAX_FILES*2{return Err(invalid());}
            let child=child.map_err(|_|storage())?;let path=child.path();let name=child.file_name();
            let at_root=path.parent()==Some(root);
            if at_root&&package_root&&!name.to_str().is_some_and(android_package_data_entry){continue;}
            let name=name.into_string().map_err(|_|invalid())?;
            // Redirects are refused even if their target would otherwise be excluded.
            crate::accounts::no_redirect(&path).map_err(|_|storage())?;
            // Reserved app metadata is rooted. An unowned nested tree is user
            // data even if one of its files happens to share a metadata name.
            if (at_root&&ignored(&name)&&!(legacy&&name=="unattended.lock"))
                ||(at_root&&skip_root_legacy&&name=="legacy"){continue;}
            let metadata=fs::symlink_metadata(&path).map_err(|_|storage())?;
            if at_root && (legacy || package_root) && name == discovery::FOLDER {
                if !metadata.is_dir() { return Err(storage()); }
                walk(root,&path,prefix,legacy,skip_root_legacy,package_root,false,depth+1,visited,out)?;
                continue;
            }
            if in_discovery && (!metadata.is_file() || !discovery::is_snapshot_file(&name)) {
                continue;
            }
            if metadata.is_dir(){
                let receipts=in_receipts||name.contains("receipt")||name=="legacy"||name=="result_history"||name=="care_reconciliation";
                if !legacy||receipts {walk(root,&path,prefix,legacy,skip_root_legacy,package_root,receipts,depth+1,visited,out)?;}
            }else if metadata.is_file(){
                if legacy_accounts_leaf(&name) { continue; }
                if name.ends_with("-wal")||name.ends_with("-shm")||name.ends_with("-journal"){return Err("请先停止原设备程序并关闭 SQLite 日志，再导出迁移包".into());}
                if !legacy||in_receipts||in_discovery||legacy_owned(&name){
                    let relative=path.strip_prefix(root).map_err(|_|storage())?.components().map(|part|part.as_os_str().to_str().ok_or_else(invalid)).collect::<Result<Vec<_>,_>>()?.join("/");
                    let relative=format!("{prefix}/{relative}");if !valid_path(&relative){return Err(invalid());}
                    out.push((path,relative));if out.len()>MAX_FILES{return Err(invalid());}
                }
            }else{return Err(storage());}
        }Ok(())
    }
    let mut out=Vec::new();let mut visited=0;walk(root,root,prefix,legacy,skip_root_legacy,package_root,false,0,&mut visited,&mut out)?;out.sort_by(|a,b|a.1.cmp(&b.1));Ok(out)
}
fn kind(path:&str)->Kind{
    match path {
        "data/accounts-v1.json"=>Kind::Accounts,"data/settings-v1.protected"=>Kind::Settings,
        "data/caretaker.protected"=>Kind::Care,"data/caretaker-journal.protected"=>Kind::CareAnchor,_=>Kind::Raw,
    }
}
fn bytes(file:&File)->Result<Zeroizing<Vec<u8>>,String>{
    let mut file=file;
    file.seek(SeekFrom::Start(0)).map_err(|_|storage())?;
    let metadata=file.metadata().map_err(|_|storage())?;
    if !metadata.is_file()||metadata.len()>MAX_FILE_BYTES as u64{return Err(invalid());}
    let mut raw=Zeroizing::new(Vec::new());file.take((MAX_FILE_BYTES+1)as u64).read_to_end(&mut raw).map_err(|_|storage())?;
    if raw.len()>MAX_FILE_BYTES{return Err(invalid());}Ok(raw)
}
fn recheck_file(path:&Path,held:&File,expected:&Identity,allow_links:bool,digest:&str)->Result<(),String>{
    crate::accounts::no_redirect(path).map_err(|_|storage())?;
    if identity(held,allow_links)?!=*expected{return Err(storage());}
    #[cfg(unix)]
    {
        // Closing another descriptor for this inode can release SQLite's POSIX locks.
        let check_path=||->Result<(),String>{
            let metadata=fs::symlink_metadata(path).map_err(|_|storage())?;
            if !metadata.is_file()||unix_identity(&metadata,allow_links)?!=*expected{return Err(storage());}
            Ok(())
        };
        check_path()?;
        if hash(&bytes(held)?)!=digest{return Err(storage());}
        check_path()
    }
    #[cfg(not(unix))]
    {
        let reopened=File::open(path).map_err(|_|storage())?;
        if identity(&reopened,allow_links)?!=*expected||hash(&bytes(&reopened)?)!=digest{return Err(storage());}
        Ok(())
    }
}
fn sqlite_snapshot_error(stage:&str,relative:&str,error:rusqlite::Error)->String{
    let class=match relative.rsplit('/').next(){
        Some("diamond_spending.sqlite3")=>"钻石账本",
        Some("free-rewards-v1.sqlite3")=>"奖励账本",
        Some("run-history-v1.sqlite3")=>"任务历史",
        Some("caretaker-events.sqlite3")=>"托管历史",
        _=>"SQLite 数据",
    };
    let detail=match error.sqlite_error(){
        Some(code)=>format!("{class} {stage}（SQLite {}）",code.extended_code),
        None=>format!("{class} {stage}"),
    };
    phase(&detail,storage())
}
#[cfg(any(target_os = "android",test))]
fn sqlite_open_detail(message:&[u8])->Option<(u32,u32,&'static str)>{
    let message=std::str::from_utf8(message).ok()?.strip_prefix("os_unix.c:")?;
    let (line,rest)=message.split_once(": (")?;
    let (errno,rest)=rest.split_once(") ")?;
    let (operation,_)=rest.split_once('(')?;
    let operation=match operation{
        "open"=>"open",
        "lstat"=>"lstat",
        "readlink"=>"readlink",
        _=>return None,
    };
    Some((line.parse().ok()?,errno.parse().ok()?,operation))
}
#[cfg(target_os = "android")]
thread_local! {
    static SQLITE_OPEN_DETAIL: std::cell::Cell<Option<(u32,u32,&'static str)>> = const { std::cell::Cell::new(None) };
}
#[cfg(target_os = "android")]
pub fn initialize_sqlite_open_diagnostics(){
    use rusqlite::ffi;
    use std::{ffi::{c_char,c_int,c_void,CStr},ptr};
    unsafe extern "C" fn capture(_: *mut c_void,code:c_int,message:*const c_char){
        if code & 0xff != ffi::SQLITE_CANTOPEN || message.is_null(){return;}
        // SQLite owns the NUL-terminated buffer for this call. Keep no path or text.
        if let Some(detail)=sqlite_open_detail(unsafe { CStr::from_ptr(message) }.to_bytes()){
            let _=SQLITE_OPEN_DETAIL.try_with(|last|last.set(Some(detail)));
        }
    }
    static INIT:std::sync::Once=std::sync::Once::new();
    // Called before the host starts any SQLite owners.
    INIT.call_once(||unsafe{
        ffi::sqlite3_config(ffi::SQLITE_CONFIG_LOG,capture as unsafe extern "C" fn(_,_,_),ptr::null_mut::<c_void>());
    });
}
fn snapshot_open(path:&Path,relative:&str)->Result<Connection,String>{
    #[cfg(target_os = "android")]
    SQLITE_OPEN_DETAIL.with(|last|last.set(None));
    Connection::open_with_flags(path,OpenFlags::SQLITE_OPEN_READ_ONLY|OpenFlags::SQLITE_OPEN_NO_MUTEX)
        .map_err(|error|{
            let detail=sqlite_snapshot_error("打开只读快照",relative,error);
            #[cfg(target_os = "android")]
            if let Some((line,errno,operation))=SQLITE_OPEN_DETAIL.with(|last|last.take()){
                return format!("{detail}（{operation} errno={errno}, VFS {line}）");
            }
            detail
        })
}
#[cfg(test)]
#[test]
fn android_sqlite_open_detail_never_returns_path_or_raw_message(){
    assert_eq!(sqlite_open_detail(b"os_unix.c:45260: (13) open(/private/workspace) - Permission denied"),Some((45260,13,"open")));
    assert_eq!(sqlite_open_detail(b"os_unix.c:45509: (2) lstat(/private/workspace) - No such file or directory"),Some((45509,2,"lstat")));
    assert_eq!(sqlite_open_detail(b"os_unix.c:45260: (13) arbitrary(/private/workspace) - input"),None);
}
fn directory(path:&Path)->Result<File,String>{
    crate::accounts::no_redirect(path).map_err(|_|storage())?;
    let mut options=std::fs::OpenOptions::new();options.read(true);
    #[cfg(windows)]{use std::os::windows::fs::OpenOptionsExt;options.custom_flags(0x02000000);}
    let file=options.open(path).map_err(|_|storage())?;
    if !file.metadata().map_err(|_|storage())?.is_dir(){return Err(storage());}Ok(file)
}
fn readonly_legacy_links(relative:&str,legacy:bool,exporting:bool)->bool{
    if !exporting||!legacy||!relative.starts_with("legacy/"){return false;}
    let leaf=relative.rsplit('/').next().unwrap_or("").to_ascii_lowercase();
    !leaf.ends_with(".protected")
        &&!["accounts-v1.json","free-rewards-v1.sqlite3","run-history-v1.sqlite3","caretaker-events.sqlite3"].contains(&leaf.as_str())
}
impl Captured {
    #[cfg(test)]
    pub(crate) fn load(data:&Path,legacy:Option<&Path>)->Result<Self,String>{Self::load_scoped(data,legacy,false,false)}
    // Export and paused return compare the same retained original source
    // under its original locks. Ordinary import remains strict.
    #[cfg(test)]
    pub(crate) fn load_for_export(data:&Path,legacy:Option<&Path>)->Result<Self,String>{Self::load_scoped(data,legacy,true,false)}
    pub(super) fn load_scoped(data:&Path,legacy:Option<&Path>,exporting:bool,package_root:bool)->Result<Self,String>{
        let mut roots=vec![(data.to_owned(),"data".to_owned(),false)];
        crate::accounts::no_redirect(data).map_err(|_|storage())?;
        let namespace=|path:&Path|->Result<PathBuf,String>{
            if path.try_exists().map_err(|_|storage())?{path.canonicalize().map_err(|_|storage())}
            else{std::path::absolute(path).map_err(|_|storage())}
        };
        let data_namespace=namespace(data)?;let mut skip_data_legacy=false;
        if let Some(legacy)=legacy {
            crate::accounts::no_redirect(legacy).map_err(|_|storage())?;
            let legacy_namespace=namespace(legacy)?;
            skip_data_legacy=legacy_namespace==data_namespace.join("legacy");
            if !skip_data_legacy&&(legacy_namespace==data_namespace||legacy_namespace.starts_with(&data_namespace)||data_namespace.starts_with(&legacy_namespace)){return Err("原始来源与应用目录重叠，未递归复制".into());}
            if !skip_data_legacy&&data.join("legacy").try_exists().map_err(|_|storage())?{
                return Err("应用目录 legacy 含有未归属原来源的数据，未合并或隐藏该目录".into());
            }
            roots.push((legacy.to_owned(),"legacy".to_owned(),true));
        }
        let mut result=Self{entries:vec![],roots,skip_data_legacy,package_root,retained:vec![],directories:vec![],databases:vec![]};let mut total=0usize;let mut parents=BTreeSet::new();
        for (root,prefix,legacy) in &result.roots {
            if root.try_exists().map_err(|_|storage())?{parents.insert(root.clone());}
            for (path,relative) in leaves(root,prefix,*legacy,!*legacy&&result.skip_data_legacy,!*legacy&&package_root)? {
                for parent in path.ancestors().skip(1){if !parent.starts_with(root){break;}parents.insert(parent.to_owned());}
                crate::accounts::no_redirect(&path).map_err(|_|storage())?;
                let allow_links=readonly_legacy_links(&relative,*legacy,exporting);
                let mut file=File::open(&path).map_err(|_|storage())?;
                let before=identity(&file,allow_links)?;
                if relative.ends_with(".sqlite3"){
                    if file.metadata().map_err(|_|storage())?.len()!=0{
                        let mut header=[0u8;20];file.read_exact(&mut header).map_err(|_|invalid())?;
                        if &header[..16]!=b"SQLite format 3\0"||header[18]!=1||header[19]!=1{return Err("SQLite 使用 WAL 或格式不可用，请先停止原设备程序并保留原日志".into());}
                    }
                    let filename=&relative;
                    let report=|stage| move |error| sqlite_snapshot_error(stage,filename,error);
                    let database=snapshot_open(&path,&relative)?;
                    database.execute_batch("PRAGMA query_only=ON; BEGIN DEFERRED;").map_err(report("开始快照读取"))?;
                    let _:i64=database.query_row("PRAGMA schema_version",[],|row|row.get(0)).map_err(report("读取快照结构"))?;
                    let check:String=database.query_row("PRAGMA quick_check",[],|row|row.get(0)).map_err(report("检查快照完整性"))?;
                    if check!="ok"{return Err(invalid());}result.databases.push((path.clone(),database));
                }
                let raw=bytes(&file)?;
                validate_legacy_transfer_file(&relative,&raw)?;
                if let Some((_, name)) = activity_discovery_key(&relative) {
                    discovery::validate_transfer_snapshot(name, &raw)?;
                }
                total=total.checked_add(raw.len()).ok_or_else(invalid)?;if total>MAX_EXPANDED_BYTES{return Err(invalid());}
                result.retained.push((path,before,hash(&raw),file,allow_links));
                result.entries.push(Entry{path:relative.clone(),kind:kind(&relative),raw});
            }
        }
        for path in parents{let held=directory(&path)?;let id=identity(&held,false)?;result.directories.push((path,id,held));}
        result.entries.sort_by(|a,b|a.path.cmp(&b.path));result.recheck()?;Ok(result)
    }
    pub(crate) fn recheck(&self)->Result<(),String>{
        for(path,expected,held)in &self.directories{
            if identity(held,false)?!=*expected||identity(&directory(path)?,false)?!=*expected{return Err(storage());}
        }
        let mut current=Vec::new();for(root,prefix,legacy)in&self.roots{current.extend(leaves(root,prefix,*legacy,!*legacy&&self.skip_data_legacy,!*legacy&&self.package_root)?.into_iter().map(|(_,relative)|relative));}
        current.sort();let mut expected:Vec<_>=self.retained.iter().map(|(path,_,_,_,_)|{
            self.roots.iter().rev().find_map(|(root,prefix,_)|path.strip_prefix(root).ok().map(|suffix|format!("{prefix}/{}",suffix.to_string_lossy().replace('\\',"/")))).ok_or_else(storage)
        }).collect::<Result<_,_>>()?;expected.sort();if current!=expected{return Err(storage());}
        for(path,expected,digest,held,allow_links)in&self.retained{
            recheck_file(path,held,expected,*allow_links,digest)?;
        }Ok(())
    }
    pub(crate) fn fingerprint(&self)->String{fingerprint(&self.entries)}
    pub(crate) fn database(&self,path:&Path)->Option<&Connection>{
        self.databases.iter().find_map(|(source,db)|(source==path).then_some(db))
    }
    pub(super) fn older_fingerprint(&self, included_lists: Option<bool>) -> String {
        fingerprint_entries(self.entries.iter().filter(|entry| {
            !entry.omitted_by_pre_discovery_export(self.package_root)
                && included_lists.is_none_or(|lists| !entry.omitted_by_older_export(lists))
        }))
    }
}
pub(crate) fn fingerprint(entries:&[Entry])->String{
    fingerprint_entries(entries.iter())
}
fn fingerprint_entries<'a>(entries: impl Iterator<Item = &'a Entry>) -> String {
    let mut ordered:Vec<_>=entries.filter(|e|!matches!(e.kind,Kind::Secret|Kind::Portable)).collect();ordered.sort_by(|a,b|a.path.cmp(&b.path));
    let mut digest=Sha256::new();for entry in ordered {digest.update((entry.path.len()as u64).to_le_bytes());digest.update(entry.path.as_bytes());digest.update((entry.raw.len()as u64).to_le_bytes());digest.update(Sha256::digest(&entry.raw));}
    format!("{digest:x}",digest=digest.finalize())
}
// Compress one original entry at a time. Neither a >1GiB concatenated
// plaintext buffer nor plaintext files are created for the authenticated bundle.
fn compress_entry(raw:&[u8])->Result<Option<Zeroizing<Vec<u8>>>,String>{
    use flate2::{Compress,Compression,FlushCompress,Status};
    if raw.is_empty(){return Ok(None);}
    let mut codec=Compress::new(Compression::fast(),true);
    let mut output=Zeroizing::new(Vec::new());let mut scratch=Zeroizing::new([0u8;64*1024]);
    loop{
        let before_in=codec.total_in();let before_out=codec.total_out();
        let offset=usize::try_from(before_in).map_err(|_|invalid())?;
        let status=codec.compress(&raw[offset..],&mut scratch[..],FlushCompress::Finish).map_err(|_|invalid())?;
        let wrote=usize::try_from(codec.total_out()-before_out).map_err(|_|invalid())?;
        let length=output.len().checked_add(wrote).ok_or_else(invalid)?;
        if length>=raw.len(){return Ok(None);}
        output.try_reserve(wrote).map_err(|_|invalid())?;output.extend_from_slice(&scratch[..wrote]);
        if status==Status::StreamEnd{
            if codec.total_in()!=raw.len()as u64{return Err(invalid());}return Ok(Some(output));
        }
        if before_in==codec.total_in()&&before_out==codec.total_out(){return Err(invalid());}
    }
}
fn inflate_entry(stored:&[u8],expected:usize)->Result<Zeroizing<Vec<u8>>,String>{
    use flate2::{Decompress,FlushDecompress,Status};
    let mut codec=Decompress::new(true);let mut output=Zeroizing::new(Vec::new());
    output.try_reserve_exact(expected).map_err(|_|invalid())?;
    let mut scratch=Zeroizing::new([0u8;64*1024]);
    loop{
        let before_in=codec.total_in();let before_out=codec.total_out();
        let offset=usize::try_from(before_in).map_err(|_|invalid())?;
        let status=codec.decompress(&stored[offset..],&mut scratch[..],FlushDecompress::None).map_err(|_|invalid())?;
        let wrote=usize::try_from(codec.total_out()-before_out).map_err(|_|invalid())?;
        if output.len().checked_add(wrote).is_none_or(|size|size>expected){return Err(invalid());}
        output.extend_from_slice(&scratch[..wrote]);
        if status==Status::StreamEnd{
            if codec.total_in()!=stored.len()as u64||output.len()!=expected{return Err(invalid());}
            return Ok(output);
        }
        if before_in==codec.total_in()&&before_out==codec.total_out(){return Err(invalid());}
    }
}
pub(crate) fn encode(entries:&[Entry],ancestors:Vec<String>)->Result<Zeroizing<Vec<u8>>,String>{
    encode_with_limits(entries,ancestors,MAX_EXPANDED_BYTES,MAX_PACKAGE_BYTES)
}
pub(super) fn encode_with_limits(entries:&[Entry],ancestors:Vec<String>,expanded_limit:usize,package_limit:usize)->Result<Zeroizing<Vec<u8>>,String>{
    let body_limit=package_limit.checked_sub(128).ok_or_else(invalid)?;
    if entries.len()>MAX_FILES||ancestors.len()>32||expanded_limit>MAX_EXPANDED_BYTES||package_limit>MAX_PACKAGE_BYTES{return Err(invalid());}
    let mut names=BTreeSet::new();let mut total=0usize;
    // Validate all original expanded lengths before producing compressed buffers.
    for entry in entries{
        if !valid_path(&entry.path)||!names.insert(entry.path.to_ascii_lowercase())||entry.raw.len()>MAX_FILE_BYTES{return Err(invalid());}
        total=total.checked_add(entry.raw.len()).ok_or_else(invalid)?;if total>expanded_limit{return Err(invalid());}
    }
    let mut rows=Vec::new();let mut packed=Vec::new();let mut stored_total=0usize;
    for entry in entries{
        let compressed=compress_entry(&entry.raw)?;
        let (codec,stored_size)=if let Some(raw)=&compressed{(Encoding::Zlib,raw.len())}else{(Encoding::Raw,entry.raw.len())};
        if codec==Encoding::Zlib&&stored_size.checked_mul(MAX_EXPANSION_RATIO).is_none_or(|limit|entry.raw.len()>limit){return Err(invalid());}
        stored_total=stored_total.checked_add(stored_size).ok_or_else(invalid)?;if stored_total>body_limit{return Err(invalid());}
        rows.push(Row{path:entry.path.clone(),kind:entry.kind,size:entry.raw.len()as u64,digest:hash(&entry.raw),codec:Some(codec),stored_size:Some(stored_size as u64)});
        packed.push(compressed);
    }
    let manifest=Manifest{schema:2,id:uuid::Uuid::new_v4().to_string(),platform:std::env::consts::OS.into(),ancestors,fingerprint:fingerprint(entries),rows};
    let header=serde_json::to_vec(&manifest).map_err(|_|invalid())?;
    let size=12usize.checked_add(header.len()).and_then(|size|size.checked_add(stored_total)).ok_or_else(invalid)?;
    if header.len()>4*1024*1024||size>body_limit{return Err(invalid());}
    let mut output=Zeroizing::new(Vec::new());output.try_reserve_exact(size).map_err(|_|invalid())?;
    output.extend_from_slice(b"NVBNDL2\0");output.extend_from_slice(&(header.len()as u32).to_le_bytes());output.extend_from_slice(&header);
    for(entry,compressed)in entries.iter().zip(packed){
        output.extend_from_slice(compressed.as_ref().map(|raw|raw.as_slice()).unwrap_or(entry.raw.as_slice()));
    }Ok(output)
}
pub(crate) fn decode(raw:&[u8])->Result<(Manifest,Vec<Entry>),String>{
    decode_with_limits(raw,MAX_EXPANDED_BYTES,MAX_PACKAGE_BYTES)
}
pub(super) fn decode_with_limits(raw:&[u8],expanded_limit:usize,package_limit:usize)->Result<(Manifest,Vec<Entry>),String>{
    if expanded_limit>MAX_EXPANDED_BYTES||package_limit>MAX_PACKAGE_BYTES||raw.len()<12||raw.len()>package_limit||&raw[..8]!=b"NVBNDL2\0"{return Err(invalid());}
    let header_size=u32::from_le_bytes(raw[8..12].try_into().map_err(|_|invalid())?)as usize;
    if header_size>4*1024*1024||header_size>raw.len()-12{return Err(invalid());}
    let manifest:Manifest=serde_json::from_slice(&raw[12..12+header_size]).map_err(|_|invalid())?;
    if ![1,2].contains(&manifest.schema)||uuid::Uuid::parse_str(&manifest.id).is_err()||!["windows","android"].contains(&manifest.platform.as_str())||manifest.rows.len()>MAX_FILES||manifest.ancestors.len()>32
        ||manifest.ancestors.iter().any(|value|value.len()!=64||!value.bytes().all(|b|b.is_ascii_hexdigit())){return Err(invalid());}
    let mut names=BTreeSet::new();let mut expanded_total=0usize;let mut stored_total=0usize;let mut layout=Vec::new();
    // All bounds, names, row kinds and codecs are checked before decompression.
    for row in &manifest.rows{
        let size=usize::try_from(row.size).map_err(|_|invalid())?;
        if !valid_path(&row.path)||!names.insert(row.path.to_ascii_lowercase())||size>MAX_FILE_BYTES
            ||row.path.rsplit('/').next().is_some_and(legacy_accounts_leaf)
            ||row.digest.len()!=64||!row.digest.bytes().all(|b|b.is_ascii_hexdigit()){return Err(invalid());}
        let(codec,stored)=match manifest.schema{
            1 if row.codec.is_none()&&row.stored_size.is_none()=>(Encoding::Raw,size),
            2=>(row.codec.ok_or_else(invalid)?,usize::try_from(row.stored_size.ok_or_else(invalid)?).map_err(|_|invalid())?),
            _=>return Err(invalid()),
        };
        if stored>package_limit||codec==Encoding::Raw&&stored!=size
            ||codec==Encoding::Zlib&&(stored==0||stored.checked_mul(MAX_EXPANSION_RATIO).is_none_or(|limit|size>limit)){return Err(invalid());}
        expanded_total=expanded_total.checked_add(size).ok_or_else(invalid)?;if expanded_total>expanded_limit{return Err(invalid());}
        stored_total=stored_total.checked_add(stored).ok_or_else(invalid)?;if stored_total>raw.len()-12-header_size{return Err(invalid());}
        if row.kind==Kind::Secret&&(!row.path.starts_with("secrets/")||size>4*1024*1024){return Err(invalid());}
        if row.kind==Kind::Portable&&!["portable/settings","portable/runtime","portable/lineage"].contains(&row.path.as_str()){return Err(invalid());}
        if !matches!(row.kind,Kind::Secret|Kind::Portable)&&!row.path.starts_with("data/")&&!row.path.starts_with("legacy/"){return Err(invalid());}
        if !matches!(row.kind,Kind::Raw|Kind::Secret|Kind::Portable)&&row.kind!=kind(&row.path){return Err(invalid());}
        if row.kind==Kind::Raw&&kind(&row.path)!=Kind::Raw{return Err(invalid());}
        layout.push((codec,size,stored));
    }
    if stored_total!=raw.len()-12-header_size{return Err(invalid());}
    let mut offset=12+header_size;let mut entries=Vec::new();let mut legacy_files=BTreeSet::new();let mut discovery_files=BTreeSet::new();
    for(row,(codec,size,stored))in manifest.rows.iter().zip(layout){
        let bytes=&raw[offset..offset+stored];
        let decoded=match codec{Encoding::Raw=>Zeroizing::new(bytes.to_vec()),Encoding::Zlib=>inflate_entry(bytes,size)?};
        if hash(&decoded)!=row.digest{return Err(invalid());}
        if let Some(file)=validate_legacy_transfer_file(&row.path,&decoded)? {
            if !legacy_files.insert(file) { return Err(invalid()); }
        }
        if let Some(key) = activity_discovery_key(&row.path) {
            if !discovery_files.insert(key) { return Err(invalid()); }
            discovery::validate_transfer_snapshot(key.1, &decoded)?;
        }
        entries.push(Entry{path:row.path.clone(),kind:row.kind,raw:decoded});offset+=stored;
    }
    if fingerprint(&entries)!=manifest.fingerprint{return Err(invalid());}Ok((manifest,entries))
}
