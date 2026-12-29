//! Android update channel. It never downloads or launches a desktop artifact.
use super::{controller, download, manifest, Architecture, Result, StagedUpdate, VerifiedUpdate};
use crate::policy::version::{release_key, VerifiedPolicy};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock},
    time::{Duration, Instant},
};
use tokio_util::sync::CancellationToken;

const POLICY_TAG: &str = "tauri-android-channel";
pub(crate) const POLICY_URL: &str = "https://github.com/scxshhree/nvshen-daily-releases/releases/download/tauri-android-channel/tauri-android-policy.json";
const PACKAGE: &str = "com.nvshen.workbench.preview";
const ABI: &str = "aarch64";
const POLICY_FILE: &str = "last-policy.json";
const APK_FILE: &str = "payload.apk";
const PART_FILE: &str = "payload.part";
static OWNER: OnceLock<Arc<Channel>> = OnceLock::new();

#[derive(Clone)]
struct Channel {
    root: PathBuf,
    package: String,
    installed: u64,
    version_code: u64,
    login_checked: Arc<Mutex<Option<Instant>>>,
}

#[derive(Clone, Debug)]
pub struct Candidate {
    pub sequence: u64,
    pub sha256: String,
    pub policy_revision: u64,
    pub version_code: u64,
}

pub fn initialize(
    files: &Path, package: &str, version_code: u64,
) -> Result<Option<controller::Controller>> {
    if package != PACKAGE || std::env::consts::ARCH != ABI {
        return Ok(None);
    }
    if version_code == 0 {
        return Err("Android 已安装版本码无效".into());
    }
    fs::create_dir_all(files).map_err(|error| error.to_string())?;
    let root = files.canonicalize().map_err(|error| error.to_string())?.join("nvshen-updates-v1");
    super::no_redirect(&root)?;
    fs::create_dir_all(&root).map_err(|error| error.to_string())?;
    super::no_redirect(&root)?;
    let installed = super::build_sequence()?;
    let channel = Arc::new(Channel { root, package: package.into(), installed, version_code,
        login_checked: Arc::new(Mutex::new(None)) });
    OWNER.set(channel.clone()).map_err(|_| "Android 更新渠道已初始化")?;
    controller::Controller::with_driver(channel, installed).map(Some)
}

fn parse(raw: &[u8], package: &str) -> Result<VerifiedPolicy> {
    let key = release_key().map_err(|error| error.to_string())?;
    parse_signed(raw, package, &key)
}

fn parse_signed(raw: &[u8], package: &str, key: &ed25519_dalek::VerifyingKey)
    -> Result<VerifiedPolicy>
{
    if package != PACKAGE {
        return Err("当前 Android 应用没有此 APK 更新渠道".into());
    }
    let policy = VerifiedPolicy::parse_android(raw, package, ABI, key)
        .map_err(|error| error.to_string())?;
    let url = manifest::trusted_url(&policy.release().url, true)?;
    let parts: Vec<_> = url.path().split('/').collect();
    let valid_segment = |value: &str| !value.is_empty() && value != "." && value != ".."
        && value.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"-._".contains(&byte));
    if parts.len() != 7 || parts[5].eq_ignore_ascii_case(POLICY_TAG)
        || !valid_segment(parts[5]) || !valid_segment(parts[6])
        || !parts[6].ends_with(".apk") || url.query().is_some()
    {
        return Err("APK 更新地址不是固定发行版本的安装包".into());
    }
    Ok(policy)
}

fn newer(policy: &VerifiedPolicy, installed: u64, installed_code: u64) -> Result<bool> {
    let release = policy.release();
    let target = policy.android_binding();
    match (release.sequence.cmp(&installed), target.version_code.cmp(&installed_code)) {
        (std::cmp::Ordering::Greater, std::cmp::Ordering::Greater) => Ok(true),
        (std::cmp::Ordering::Equal, std::cmp::Ordering::Equal)
        | (std::cmp::Ordering::Less, std::cmp::Ordering::Less) => Ok(false),
        _ => Err("APK 发布序列与 Android 版本码不一致".into()),
    }
}

impl Channel {
    fn offline_login(&self) -> Result<VerifiedPolicy> {
        let policy = fallback_policy(self.previous()?, &self.package)?;
        self.accept(&policy)?;
        *self.login_checked.lock().map_err(|_| "Android 版本状态不可用")? = Some(Instant::now());
        Ok(policy)
    }

    fn previous(&self) -> Result<Option<VerifiedPolicy>> {
        let path = self.root.join(POLICY_FILE);
        super::no_redirect(&path)?;
        match fs::symlink_metadata(&path) {
            Ok(meta) if meta.is_file() => parse(&super::limited_json(&path)?, &self.package).map(Some),
            Ok(_) => Err("APK 已验证策略路径无效".into()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error.to_string()),
        }
    }

    fn accept(&self, policy: &VerifiedPolicy) -> Result<()> {
        let _ = newer(policy, self.installed, self.version_code)?;
        let _lock = super::UpdateLock::acquire(&self.root)?;
        if let Some(previous) = self.previous()? {
            policy.accept_after(&previous).map_err(|error| error.to_string())?;
            if previous.revision() == policy.revision() {
                return Ok(());
            }
        }
        let value: serde_json::Value = serde_json::from_slice(
            &policy.encoded().map_err(|error| error.to_string())?,
        ).map_err(|error| error.to_string())?;
        super::atomic_json(&self.root.join(POLICY_FILE), &value)
    }

    fn can_reuse(&self, policy: &VerifiedPolicy) -> Result<bool> {
        let file = self.root.join(APK_FILE);
        super::no_redirect(&file)?;
        Ok(match fs::metadata(&file) {
            Ok(meta) if meta.is_file() && meta.len() == policy.release().size =>
                super::hash(&file)? == policy.release().sha256,
            Ok(meta) if !meta.is_file() => return Err("APK 暂存路径不是普通文件".into()),
            Ok(_) => false,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
            Err(error) => return Err(error.to_string()),
        })
    }

    fn clear_installed_payload(&self, policy: &VerifiedPolicy) -> Result<()> {
        let _lock = super::UpdateLock::acquire(&self.root)?;
        self.assert_current(policy)?;
        // This fingerprint is for the package that is already installed, not
        // for another download or a prior rollback package.
        if policy.release().sequence == self.installed && self.can_reuse(policy)? {
            let path = self.root.join(APK_FILE);
            super::no_redirect(&path)?;
            fs::remove_file(path).map_err(|error| error.to_string())?;
        }
        Ok(())
    }

    fn assert_current(&self, policy: &VerifiedPolicy) -> Result<()> {
        let current = self.previous()?.ok_or("未找到已验证的 APK 发布策略")?;
        if policy.revision() != current.revision()
            || policy.release() != current.release()
            || policy.android_binding() != current.android_binding()
        {
            return Err("APK 发布策略已经变化，请重新检查并下载".into());
        }
        Ok(())
    }

    async fn fetch(&self, cancel: &CancellationToken) -> Result<Option<VerifiedUpdate>> {
        let client = download::client()?;
        let raw = match download::document_optional(&client, POLICY_URL, 65536, cancel).await? {
            Some(raw) => raw,
            None if self.previous()?.is_none() => return Err("Android APK 发布渠道尚未上线".into()),
            None => return Err("已验证的 Android APK 发布渠道暂不可用".into()),
        };
        let policy = parse(&raw, &self.package)?;
        if cancel.is_cancelled() {
            return Err("更新检查已取消".into());
        }
        self.accept(&policy)?;
        if newer(&policy, self.installed, self.version_code)? {
            VerifiedUpdate::from_android(&policy, self.installed, Architecture::Aarch64).map(Some)
        } else {
            self.clear_installed_payload(&policy)?;
            Ok(None)
        }
    }
}

impl controller::Driver for Channel {
    fn check(&self, cancel: CancellationToken) -> controller::UpdateFuture<Option<VerifiedUpdate>> {
        let owner = self.clone();
        Box::pin(async move { owner.fetch(&cancel).await })
    }

    fn stage(
        &self, update: VerifiedUpdate, cancel: CancellationToken, progress: controller::Progress,
    ) -> controller::UpdateFuture<StagedUpdate> {
        let owner = self.clone();
        Box::pin(async move {
            let raw = serde_json::to_vec(&update.policy).map_err(|error| error.to_string())?;
            let policy = parse(&raw, &owner.package)?;
            if update.android_version_code() != Some(policy.android_binding().version_code)
                || !newer(&policy, owner.installed, owner.version_code)?
            {
                return Err("APK 更新版本已变化".into());
            }
            let stage = StagedUpdate {
                request: owner.root.join(APK_FILE),
                sequence: policy.release().sequence,
                sha256: policy.release().sha256.clone(),
            };
            // Only one partial APK may exist, even if Android kills the process.
            let _download = super::UpdateLock::acquire_named(
                &owner.root, "payload.lock", "另一个 APK 下载尚未结束",
            )?;
            let part = owner.root.join(PART_FILE);
            super::no_redirect(&part)?;
            match fs::remove_file(&part) {
                Ok(()) => (),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => (),
                Err(error) => return Err(error.to_string()),
            }
            {
                let _lock = super::UpdateLock::acquire(&owner.root)?;
                owner.assert_current(&policy)?;
                if cancel.is_cancelled() {
                    return Err("更新下载已取消".into());
                }
                if owner.can_reuse(&policy)? {
                    progress(policy.release().size, policy.release().size);
                    return Ok(stage);
                }
            }
            let temp = tempfile::Builder::new().prefix(PART_FILE).rand_bytes(0)
                .tempfile_in(&owner.root).map_err(|error| error.to_string())?;
            let temp = download::apk_temp(policy.release(), temp, &cancel, &progress).await?;
            let _lock = super::UpdateLock::acquire(&owner.root)?;
            owner.assert_current(&policy)?;
            if cancel.is_cancelled() {
                return Err("更新下载已取消".into());
            }
            super::no_redirect(&stage.request)?;
            temp.persist(&stage.request).map_err(|error| error.to_string())?;
            Ok(stage)
        })
    }

    fn launch(&self, _stage: &StagedUpdate, _restart: bool) -> Result<PathBuf> {
        Err("Android APK 只能通过设备的系统安装界面确认".into())
    }
}

pub(crate) fn accept_login_policy(raw: &[u8]) -> Result<VerifiedPolicy> {
    let owner = OWNER.get().ok_or("Android APK 发布渠道未初始化，未登录")?;
    let policy = parse(raw, &owner.package)?;
    owner.accept(&policy)?;
    *owner.login_checked.lock().map_err(|_| "Android 版本状态不可用")? = Some(Instant::now());
    Ok(policy)
}

pub(crate) fn recent_login_policy() -> Result<Option<VerifiedPolicy>> {
    let owner = OWNER.get().ok_or("Android APK 发布渠道未初始化，未登录")?;
    let recent = owner.login_checked.lock().map_err(|_| "Android 版本状态不可用")?
        .is_some_and(|checked| checked.elapsed() < Duration::from_secs(600));
    if recent { fallback_policy(owner.previous()?, &owner.package).map(Some) } else { Ok(None) }
}

fn fallback_policy(previous: Option<VerifiedPolicy>, package: &str) -> Result<VerifiedPolicy> {
    // A newer signed minimum is retained even while the release host is offline.
    previous.map(Ok).unwrap_or_else(|| parse(
        include_bytes!("../../../../data/android-login-policy.json"), package,
    ))
}

pub(crate) fn offline_login_policy() -> Result<VerifiedPolicy> {
    let owner = OWNER.get().ok_or("Android APK 发布渠道未初始化，未登录")?;
    owner.offline_login()
}

/// Lease the exact verified pending file while it is handed to the installer.
pub struct InstallFile {
    path: PathBuf,
    _lock: super::UpdateLock,
}
impl InstallFile {
    pub fn path(&self) -> &Path {
        &self.path
    }
}

pub fn prepare_file(candidate: &Candidate) -> Result<InstallFile> {
    let owner = OWNER.get().ok_or("Android APK 发布渠道未初始化")?;
    let lock = super::UpdateLock::acquire(&owner.root)?;
    let policy = owner.previous()?.ok_or("未找到已验证的 APK 发布策略")?;
    if policy.revision() != candidate.policy_revision
        || policy.release().sequence != candidate.sequence
        || policy.release().sha256 != candidate.sha256
        || policy.android_binding().version_code != candidate.version_code
        || !newer(&policy, owner.installed, owner.version_code)?
        || !owner.can_reuse(&policy)?
    {
        return Err("暂存 APK 或发布策略已变化，请重新检查并下载".into());
    }
    let path = owner.root.join(APK_FILE);
    check_apk(&path)?;
    Ok(InstallFile { path, _lock: lock })
}

pub(super) fn check_apk(path: &Path) -> Result<()> {
    super::no_redirect(path)?;
    let file = fs::File::open(path).map_err(|error| error.to_string())?;
    let mut apk = zip::ZipArchive::new(file).map_err(|_| "更新包不是有效的 APK")?;
    for name in ["AndroidManifest.xml", "lib/arm64-v8a/libnvshen_desktop_lib.so"] {
        let entry = apk.by_name(name).map_err(|_| "APK 缺少应用清单或 ARM64 原生库")?;
        if !entry.is_file() || entry.size() == 0 {
            return Err("APK 缺少应用清单或 ARM64 原生库".into());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::{engine::general_purpose::STANDARD, Engine};
    use ed25519_dalek::{Signer, SigningKey};
    use serde_json::{json, Value};
    use std::io::Write;

    fn sign(value: &mut Value, key: &SigningKey) {
        let raw = crate::policy::version::canonical(value).unwrap();
        value["signature"] = json!(STANDARD.encode(key.sign(&raw).to_bytes()));
    }

    fn document(key: &SigningKey) -> Value {
        let mut release = json!({
            "schema":1,"product":"nvshen-daily","version":"0.2.1","build":"test",
            "sequence":101,"size":5,"sha256":"a".repeat(64),
            "url":"https://github.com/scxshhree/nvshen-daily-releases/releases/download/v-test/update.apk",
            "notes":"","published_at":1,"signature":""
        });
        sign(&mut release, key);
        let mut policy = json!({
            "schema":1,"product":"nvshen-daily","revision":5,"minimum_sequence":101,
            "allow_rollback":false,"release":release,
            "android":{"package_name":PACKAGE,"architecture":ABI,"version_code":2001},"signature":""
        });
        sign(&mut policy, key);
        policy
    }

    fn verify(raw: &Value, key: &SigningKey) -> Result<VerifiedPolicy> {
        parse_signed(&serde_json::to_vec(raw).unwrap(), PACKAGE, &key.verifying_key())
    }

    #[test]
    fn android_login_offline_baseline_is_signed_and_keeps_newer_required_policy() {
        let baseline = fallback_policy(None, PACKAGE).unwrap();
        assert_eq!(baseline.release().sequence, 202612010004);
        assert_eq!(baseline.android_binding().version_code, 2129);
        assert!(!baseline.requires_update(202612010005));
        assert!(fallback_policy(None, "other.package").is_err());
        let key = SigningKey::from_bytes(&[27; 32]);
        let stricter = verify(&document(&key), &key).unwrap();
        let retained = fallback_policy(Some(stricter), PACKAGE).unwrap();
        assert!(retained.requires_update(100));
        assert_eq!(retained.revision(), 5);
    }

    #[test]
    fn android_first_offline_login_persists_the_exact_verified_baseline() {
        let root = tempfile::tempdir().unwrap();
        let owner = Channel { root: root.path().to_owned(), package: PACKAGE.into(),
            installed: 202612010006, version_code: 2130,
            login_checked: Arc::new(Mutex::new(None)) };
        assert!(owner.previous().unwrap().is_none());
        let first = owner.offline_login().unwrap();
        assert_eq!(owner.previous().unwrap().unwrap().encoded().unwrap(), first.encoded().unwrap());
        assert!(owner.login_checked.lock().unwrap().is_some());
        let original = fs::read(root.path().join(POLICY_FILE)).unwrap();
        owner.offline_login().unwrap();
        assert_eq!(fs::read(root.path().join(POLICY_FILE)).unwrap(), original);
        fs::write(root.path().join(POLICY_FILE), b"{}").unwrap();
        assert!(owner.offline_login().is_err());
        assert_eq!(fs::read(root.path().join(POLICY_FILE)).unwrap(), b"{}");
    }

    #[test]
    fn apk_policy_binds_platform_package_abi_and_version_code() {
        let policy_url = manifest::trusted_url(POLICY_URL, true).unwrap();
        let policy_path: Vec<_> = policy_url.path_segments().unwrap().collect();
        assert_eq!(policy_path[4..], [POLICY_TAG, "tauri-android-policy.json"]);

        let key = SigningKey::from_bytes(&[27; 32]);
        let valid = document(&key);
        let policy = verify(&valid, &key).unwrap();
        assert!(policy.requires_update(100));
        assert!(newer(&policy, 100, 2000).unwrap());
        assert!(!newer(&policy, 101, 2001).unwrap());
        assert!(!newer(&policy, 102, 2002).unwrap());
        assert!(newer(&policy, 100, 2001).is_err());
        assert!(newer(&policy, 100, 2002).is_err());
        assert!(newer(&policy, 101, 2000).is_err());
        let update = VerifiedUpdate::from_android(&policy, 100, Architecture::Aarch64).unwrap();
        assert_eq!(update.android_version_code(), Some(2001));
        assert!(update.replay().is_err());
        assert!(VerifiedPolicy::parse(&policy.encoded().unwrap()).is_err());
        assert!(parse(&policy.encoded().unwrap(), PACKAGE).is_err());
        for (pointer, value) in [
            ("/android/package_name", json!("other.app")),
            ("/android/architecture", json!("x86_64")),
            ("/android/version_code", json!(0)),
            ("/allow_rollback", json!(true)),
        ] {
            let mut bad = valid.clone();
            *bad.pointer_mut(pointer).unwrap() = value;
            assert!(verify(&bad, &key).is_err());
            sign(&mut bad, &key);
            assert!(verify(&bad, &key).is_err());
        }
        for url in [
            "https://github.com/scxshhree/nvshen-daily-releases/releases/download/v-test/update.exe",
            "https://github.com/scxshhree/nvshen-daily-releases/releases/download/v-test/update.apk?q=1",
            "https://github.com/scxshhree/nvshen-daily-releases/releases/latest/download/update.apk",
            "https://github.com/scxshhree/nvshen-daily-releases/releases/download/tauri-android-channel/update.apk",
            "https://github.com/scxshhree/nvshen-daily-releases/releases/download/TAURI-ANDROID-CHANNEL/update.apk",
        ] {
            let mut bad = valid.clone();
            bad["release"]["url"] = json!(url);
            sign(&mut bad["release"], &key);
            sign(&mut bad, &key);
            assert!(verify(&bad, &key).is_err());
        }
    }

    #[test]
    fn apk_policy_rejects_older_or_equivocating_signed_releases() {
        let key = SigningKey::from_bytes(&[37; 32]);
        let valid = document(&key);
        let previous = verify(&valid, &key).unwrap();
        for (revision, code, sequence, digest) in [
            (4, 2001, 101, "a"), (5, 2002, 102, "a"), (6, 2000, 100, "a"),
            (6, 2001, 102, "a"), (6, 2002, 101, "a"), (6, 2001, 101, "b"),
        ] {
            let mut next = valid.clone();
            next["revision"] = json!(revision);
            next["minimum_sequence"] = json!(sequence);
            next["android"]["version_code"] = json!(code);
            next["release"]["sequence"] = json!(sequence);
            next["release"]["sha256"] = json!(digest.repeat(64));
            sign(&mut next["release"], &key);
            sign(&mut next, &key);
            assert!(verify(&next, &key).unwrap().accept_after(&previous).is_err());
        }
        let mut next = valid;
        next["revision"] = json!(6);
        next["minimum_sequence"] = json!(100);
        sign(&mut next, &key);
        assert!(verify(&next, &key).unwrap().accept_after(&previous).is_ok());
    }

    #[test]
    fn apk_entry_check_rejects_zip_and_wrong_abi() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(APK_FILE);
        for (entry, ok) in [
            ("lib/x86_64/libnvshen_desktop_lib.so", false),
            ("lib/arm64-v8a/libnvshen_desktop_lib.so", true),
        ] {
            let file = fs::File::create(&path).unwrap();
            let mut zip = zip::ZipWriter::new(file);
            for name in ["AndroidManifest.xml", entry] {
                zip.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
                zip.write_all(b"fixture").unwrap();
            }
            zip.finish().unwrap();
            assert_eq!(check_apk(&path).is_ok(), ok);
        }
    }
}
