//! Signed standalone Windows EXE updates. Native pending attempts fence replacement; business rows are never changed.
//! A copied helper waits for the original process identity to exit before replacement.
mod apply;
#[cfg(any(target_os = "android", test))]
pub mod android;
pub mod controller;
mod download;
mod manifest;
mod process;
mod retention;

pub use apply::{launch_after_exit, run_cli_mode, ApplyReceipt};
#[cfg(windows)]
pub use apply::release_selfcheck;
#[cfg(windows)]
pub use apply::recovery::{finish_interrupted_replacement, StartupRecovery};
pub use download::{check_update, stage_update, StagedUpdate};
pub use manifest::{Architecture, VerifiedUpdate};

use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
};

#[cfg(target_os = "android")]
static ANDROID_BUILD_SEQUENCE: std::sync::OnceLock<u64> = std::sync::OnceLock::new();

#[cfg(target_os = "android")]
pub fn bind_android_build_sequence(sequence: u64) -> Result<()> {
    if !(1..=9_007_199_254_740_991).contains(&sequence) {
        return Err("Android 发行序列号无效".into());
    }
    if *ANDROID_BUILD_SEQUENCE.get_or_init(|| sequence) != sequence {
        return Err("Android 发行序列号已经绑定".into());
    }
    Ok(())
}

/// Windows uses the compiled value; Android binds the installed APK manifest.
pub fn build_sequence() -> Result<u64> {
    #[cfg(target_os = "android")]
    if let Some(&sequence) = ANDROID_BUILD_SEQUENCE.get() {
        return Ok(sequence);
    }
    #[cfg(all(target_os = "android", not(test)))]
    return Err("未能核对已安装 APK 的发行序列号".into());
    #[cfg(any(not(target_os = "android"), test))]
    {
        option_env!("NVSHEN_TAURI_BUILD_SEQUENCE")
            .unwrap_or("202611130001")
            .parse::<u64>()
            .ok()
            .filter(|value| *value >= 202611130001)
            .ok_or_else(|| "Tauri 发行序列号无效".into())
    }
}
const PUBLIC_KEY: &str = "-----BEGIN PUBLIC KEY-----\nMCowBQYDK2VwAyEAHcapp0CtZbvlRUjHGp4anr/QK2vjY8QxOU45KzRNxUc=\n-----END PUBLIC KEY-----";
const POLICY_URL: &str = "https://github.com/scxshhree/nvshen-daily-releases/releases/latest/download/update-policy.json";
const ARTIFACT_URL: &str = "https://github.com/scxshhree/nvshen-daily-releases/releases/latest/download/tauri-artifact.json";
type Result<T> = std::result::Result<T, String>;

fn no_redirect(path: &Path) -> Result<()> {
    crate::accounts::no_redirect(path).map_err(|_| "更新路径包含链接或无法检查".into())
}
fn hash(path: &Path) -> Result<String> {
    no_redirect(path)?;
    let mut file = File::open(path).map_err(|e| format!("无法读取更新文件：{e}"))?;
    let mut digest = Sha256::new();
    let mut buffer = [0_u8; 65536];
    loop {
        let n = file.read(&mut buffer).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        digest.update(&buffer[..n]);
    }
    let value = format!("{:x}", digest.finalize());
    Ok(value)
}
fn atomic_json(path: &Path, value: &impl serde::Serialize) -> Result<()> {
    no_redirect(path)?;
    let parent = path.parent().ok_or("更新文件没有父目录")?;
    let mut temp = tempfile::NamedTempFile::new_in(parent).map_err(|e| e.to_string())?;
    serde_json::to_writer(&mut temp, value).map_err(|e| e.to_string())?;
    temp.flush().map_err(|e| e.to_string())?;
    temp.as_file().sync_all().map_err(|e| e.to_string())?;
    temp.persist(path).map_err(|e| e.to_string())?;
    Ok(())
}
fn limited_json(path: &Path) -> Result<Vec<u8>> {
    no_redirect(path)?;
    let mut bytes = Vec::new();
    File::open(path)
        .map_err(|e| e.to_string())?
        .take(131073)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() > 131072 {
        return Err("更新记录过大".into());
    }
    Ok(bytes)
}
fn canonical_exe(path: &Path) -> Result<PathBuf> {
    no_redirect(path)?;
    let path = fs::canonicalize(path).map_err(|e| e.to_string())?;
    if !path.is_file()
        || !path
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("exe"))
    {
        return Err("只能更新独立 EXE 主程序".into());
    }
    Ok(path)
}
fn update_root_path(target: &Path) -> Result<PathBuf> {
    Ok(target
        .parent()
        .ok_or("主程序目录无效")?
        .join("app_updates")
        .join("tauri-v1"))
}
fn root_for(target: &Path) -> Result<PathBuf> {
    let root = update_root_path(target)?;
    no_redirect(&root)?;
    fs::create_dir_all(&root).map_err(|e| e.to_string())?;
    Ok(root)
}
fn accept_policy(root: &Path, update: &VerifiedUpdate) -> Result<()> {
    let path = root.join("last-policy.json");
    if path.exists() {
        let previous = crate::policy::version::VerifiedPolicy::parse(&limited_json(&path)?)
            .map_err(|e| e.to_string())?;
        let next = crate::policy::version::VerifiedPolicy::parse(
            &serde_json::to_vec(&update.policy).map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
        next.accept_after(&previous).map_err(|e| e.to_string())?;
    }
    Ok(())
}
// Keep both namespace objects alive without DELETE sharing. The kernel lease
// cannot silently become a lock on a renamed old file while a new path is used.
#[derive(PartialEq, Eq)]
struct LockFileId(u64, u64);
fn lock_file_id(file: &File) -> Result<LockFileId> {
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Storage::FileSystem::{
            GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION,
        };
        let mut info = std::mem::MaybeUninit::<BY_HANDLE_FILE_INFORMATION>::zeroed();
        if unsafe { GetFileInformationByHandle(file.as_raw_handle(), info.as_mut_ptr()) } == 0 {
            return Err("无法核实更新锁的物理身份".into());
        }
        let info = unsafe { info.assume_init() };
        Ok(LockFileId(u64::from(info.dwVolumeSerialNumber),
            (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow)))
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let info = file.metadata().map_err(|e| e.to_string())?;
        Ok(LockFileId(info.dev(), info.ino()))
    }
    #[cfg(not(any(windows, unix)))]
    {
        let _ = file;
        Err("无法核实更新锁的物理身份".into())
    }
}
fn lock_directory(path: &Path) -> Result<File> {
    no_redirect(path)?;
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(0x1 | 0x2).custom_flags(0x02000000);
    }
    let directory = options.open(path).map_err(|e| e.to_string())?;
    if !directory.metadata().map_err(|e| e.to_string())?.is_dir() {
        return Err("更新锁父路径不是目录".into());
    }
    Ok(directory)
}
struct UpdateLock {
    file: File,
    _directory: File,
}
impl UpdateLock {
    fn acquire(root: &Path) -> Result<Self> {
        Self::acquire_named(root, "update.lock", "另一个更新操作尚未结束")
    }
    fn acquire_named(root: &Path, name: &str, busy: &str) -> Result<Self> {
        use fs2::FileExt;
        let directory = lock_directory(root)?;
        let directory_id = lock_file_id(&directory)?;
        let path = root.join(name);
        no_redirect(&path)?;
        let mut options = OpenOptions::new();
        options.read(true).write(true).create(true).truncate(false);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            options.share_mode(0x1 | 0x2);
        }
        let file = options.open(&path).map_err(|e| e.to_string())?;
        file.try_lock_exclusive().map_err(|_| busy.to_string())?;
        no_redirect(&path)?;
        if lock_file_id(&lock_directory(root)?)? != directory_id
            || lock_file_id(&File::open(&path).map_err(|e| e.to_string())?)? != lock_file_id(&file)?
        {
            return Err("更新锁的目录或文件身份已变化".into());
        }
        Ok(Self { file, _directory: directory })
    }
}
impl Drop for UpdateLock {
    fn drop(&mut self) {
        let _ = fs2::FileExt::unlock(&self.file);
    }
}

#[cfg(test)]
mod tests;
