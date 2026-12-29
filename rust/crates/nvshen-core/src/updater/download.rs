use super::*;
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;

pub(super) fn client() -> Result<reqwest::Client> {
    reqwest::Client::builder()
        .connect_timeout(std::time::Duration::from_secs(6))
        .timeout(std::time::Duration::from_secs(300))
        .no_gzip()
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() >= 5
                || manifest::trusted_url(attempt.url().as_str(), false).is_err()
            {
                attempt.error("更新重定向离开发行源")
            } else {
                attempt.follow()
            }
        }))
        .build()
        .map_err(|e| e.to_string())
}
pub(super) async fn document(
    client: &reqwest::Client,
    url: &str,
    maximum: usize,
    cancel: &CancellationToken,
) -> Result<Vec<u8>> {
    document_optional(client, url, maximum, cancel)
        .await?.ok_or_else(|| "更新服务返回 HTTP 404".into())
}
pub(super) async fn document_optional(
    client: &reqwest::Client,
    url: &str,
    maximum: usize,
    cancel: &CancellationToken,
) -> Result<Option<Vec<u8>>> {
    let mut response = tokio::select! { biased;
        _ = cancel.cancelled() => return Err("更新检查已取消".into()),
        response = client.get(url).header("User-Agent", "NvshenDaily-Tauri/0.2.0").send() => response.map_err(|e| e.to_string())?
    };
    if response.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    if response.status() != reqwest::StatusCode::OK {
        return Err(format!("更新服务返回 {}", response.status()));
    }
    let mut output = Vec::new();
    loop {
        let chunk = tokio::select! { biased;
            _ = cancel.cancelled() => return Err("更新检查已取消".into()),
            chunk = response.chunk() => chunk.map_err(|e| e.to_string())?
        };
        let Some(chunk) = chunk else {
            break;
        };
        if output
            .len()
            .checked_add(chunk.len())
            .is_none_or(|size| size > maximum)
        {
            return Err("更新清单过大".into());
        }
        output.extend_from_slice(&chunk);
    }
    Ok(Some(output))
}

/// Fetch fixed public endpoints; previous must be the last verified policy.
/// No credentials, account database or game transport are used.
pub async fn check_update(
    installed: u64,
    previous: Option<&[u8]>,
    cancel: &CancellationToken,
) -> Result<VerifiedUpdate> {
    if !cfg!(windows) {
        return Err("独立 EXE 更新目前仅支持 Windows".into());
    }
    let client = client()?;
    let policy = document(&client, POLICY_URL, 65536, cancel).await?;
    let artifact = document(&client, ARTIFACT_URL, 16384, cancel).await?;
    VerifiedUpdate::parse(
        &policy,
        &artifact,
        installed,
        Architecture::current()?,
        previous,
    )
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Request {
    pub(super) schema: u8,
    pub(super) target: PathBuf,
    pub(super) old_sha256: String,
    pub(super) installed_sequence: u64,
    pub(super) policy: serde_json::Value,
    pub(super) artifact: manifest::Artifact,
    pub(super) architecture: Architecture,
    pub(super) process: process::Identity,
    pub(super) nonce: String,
    pub(super) restart: bool,
}
#[derive(Clone, Debug, Serialize)]
pub struct StagedUpdate {
    pub request: PathBuf,
    pub sequence: u64,
    pub sha256: String,
}

struct StreamFile {
    file: tempfile::NamedTempFile,
    size: u64,
    expected: u64,
    digest: Sha256,
}
impl StreamFile {
    #[cfg(test)]
    fn new(directory: &Path, expected: u64) -> Result<Self> {
        Ok(Self::from_file(tempfile::NamedTempFile::new_in(directory).map_err(|e| e.to_string())?, expected))
    }
    fn from_file(file: tempfile::NamedTempFile, expected: u64) -> Self {
        Self {
            file,
            size: 0,
            expected,
            digest: Sha256::new(),
        }
    }
    fn chunk(&mut self, chunk: &[u8], cancel: &CancellationToken) -> Result<()> {
        if cancel.is_cancelled() {
            return Err("更新下载已取消".into());
        }
        self.size = self
            .size
            .checked_add(chunk.len() as u64)
            .ok_or("更新包长度溢出")?;
        if self.size > self.expected {
            return Err("更新包超出签名长度".into());
        }
        self.file.write_all(chunk).map_err(|e| e.to_string())?;
        self.digest.update(chunk);
        Ok(())
    }
    fn finish(
        self,
        path: &Path,
        expected_hash: &str,
        architecture: Architecture,
        cancel: &CancellationToken,
    ) -> Result<()> {
        self.verified(expected_hash, cancel, |candidate| architecture.check_pe(candidate))?
            .persist_noclobber(path)
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    fn verified(
        mut self, expected_hash: &str, cancel: &CancellationToken,
        check: impl FnOnce(&Path) -> Result<()>,
    ) -> Result<tempfile::NamedTempFile> {
        if cancel.is_cancelled() {
            return Err("更新下载已取消".into());
        }
        if self.size != self.expected || format!("{:x}", self.digest.finalize()) != expected_hash {
            return Err("更新包大小或 SHA256 不匹配".into());
        }
        self.file.flush().map_err(|e| e.to_string())?;
        self.file.as_file().sync_all().map_err(|e| e.to_string())?;
        check(self.file.path())?;
        Ok(self.file)
    }
}

async fn payload_stream(
    release: &crate::policy::version::Manifest,
    file: tempfile::NamedTempFile,
    cancel: &CancellationToken,
    progress: &controller::Progress,
) -> Result<StreamFile> {
    let client = client()?;
    let url = manifest::trusted_url(&release.url, true)?;
    let mut response = tokio::select! { biased;
        _ = cancel.cancelled() => return Err("更新下载已取消".into()),
        response = client.get(url).header("Accept-Encoding","identity").send() => response.map_err(|e| e.to_string())?
    };
    if response.status() != reqwest::StatusCode::OK {
        return Err(format!("更新下载返回 {}", response.status()));
    }
    if response.headers().get(reqwest::header::CONTENT_ENCODING).is_some_and(|value| value != "identity")
        || response.content_length().is_some_and(|size| size != release.size)
    {
        return Err("更新下载的编码或长度不匹配".into());
    }
    let mut stream = StreamFile::from_file(file, release.size);
    progress(0, release.size);
    loop {
        let chunk = tokio::select! { biased;
            _ = cancel.cancelled() => return Err("更新下载已取消".into()),
            chunk = response.chunk() => chunk.map_err(|e| e.to_string())?
        };
        let Some(chunk) = chunk else { break; };
        stream.chunk(&chunk, cancel)?;
        progress(stream.size, release.size);
    }
    Ok(stream)
}

#[cfg(any(target_os = "android", test))]
pub(super) async fn apk_temp(
    release: &crate::policy::version::Manifest,
    file: tempfile::NamedTempFile,
    cancel: &CancellationToken,
    progress: &controller::Progress,
) -> Result<tempfile::NamedTempFile> {
    payload_stream(release, file, cancel, progress).await?
        .verified(&release.sha256, cancel, super::android::check_apk)
}

/// Download to a new owned staging directory, verify bytes/PE and then atomically
/// publish the request. A missing request means no installable pending update.
pub async fn stage_update(update:&VerifiedUpdate,target:&Path,cancel:&CancellationToken)->Result<StagedUpdate> {
    stage_update_observed(update,target,cancel,std::sync::Arc::new(|_,_|{})).await
}
pub async fn stage_update_observed(
    update: &VerifiedUpdate,
    target: &Path,
    cancel: &CancellationToken,
    progress: std::sync::Arc<dyn Fn(u64,u64)+Send+Sync>,
) -> Result<StagedUpdate> {
    if !cfg!(windows) {
        return Err("独立 EXE 更新目前仅支持 Windows".into());
    }
    if cancel.is_cancelled() {
        return Err("更新下载已取消".into());
    }
    let update = update.replay()?;
    if update.installed_sequence != build_sequence()? {
        return Err("更新请求的本机版本不匹配".into());
    }
    let target = canonical_exe(target)?;
    let current = canonical_exe(&std::env::current_exe().map_err(|e| e.to_string())?)?;
    if target != current {
        return Err("只能从当前独立主程序准备更新".into());
    }
    update.architecture().check_pe(&target)?;
    let root = root_for(&target)?;
    let _lock = UpdateLock::acquire(&root)?;
    accept_policy(&root, &update)?;
    let process = process::Identity::current(&target)?;
    let old_sha256 = hash(&target)?;
    if let Some(staged)=super::retention::reuse_locked(&target,&update)? {
        atomic_json(&root.join("last-policy.json"),&update.policy)?;
        progress(update.release.size,update.release.size);
        if cancel.is_cancelled() { return Err("更新下载已取消".into()); }
        return Ok(staged);
    }
    let nonce = uuid::Uuid::new_v4().simple().to_string();
    let folder = root.join(&nonce);
    fs::create_dir(&folder).map_err(|e| e.to_string())?;
    let result: Result<StagedUpdate> = async {
        let file = tempfile::NamedTempFile::new_in(&folder).map_err(|error| error.to_string())?;
        let stream = payload_stream(&update.release, file, cancel, &progress).await?;
        stream.finish(&folder.join("payload.exe"), &update.release.sha256, update.architecture(), cancel)?;
        progress(update.release.size,update.release.size);
        if hash(&target)? != old_sha256 { return Err("主程序在下载期间已变化".into()); }
        let request = Request { schema:1,target:target.clone(),old_sha256,installed_sequence:update.installed_sequence,
            policy:update.policy.clone(),artifact:update.artifact.clone(),architecture:update.architecture(),
            process,nonce,restart:false };
        let path = folder.join("request.json");
        atomic_json(&path,&request)?;
        atomic_json(&root.join("last-policy.json"),&update.policy)?;
        let staged=StagedUpdate { request:path,sequence:update.release.sequence,sha256:update.release.sha256.clone() };
        if let Err(error)=super::retention::finish_locked(&target,&staged) {
            atomic_json(&folder.join("retention-error.json"),&serde_json::json!({"error":error,"newStagedPayloadPreserved":true}))?;
        }
        Ok(staged)
    }.await;
    if let Err(error)=&result {
        if let Err(cleanup)=super::retention::failed_download(&folder,&update,error) {
            let _=atomic_json(&folder.join("download-cleanup-error.json"),&serde_json::json!({"error":error,"cleanupError":cleanup,"evidencePreserved":true}));
        }
    }
    result
}

#[cfg(test)]
pub(super) fn fixture_stream(
    directory: &Path,
    chunks: &[&[u8]],
    size: u64,
    digest: &str,
    architecture: Architecture,
    cancel: &CancellationToken,
) -> Result<PathBuf> {
    let path = directory.join("payload.exe");
    let mut stream = StreamFile::new(directory, size)?;
    for chunk in chunks {
        stream.chunk(chunk, cancel)?;
    }
    stream.finish(&path, digest, architecture, cancel)?;
    Ok(path)
}

// Add to download.rs, using its existing client/document functions.
pub async fn check_update_status(
    installed: u64,
    previous: Option<&[u8]>,
    cancel: &CancellationToken,
) -> Result<Option<VerifiedUpdate>> {
    if !cfg!(windows) {
        return Err("独立 EXE 更新目前仅支持 Windows".into());
    }
    let client = client()?;
    let policy = document(&client, POLICY_URL, 65536, cancel).await?;
    let artifact = document(&client, ARTIFACT_URL, 16384, cancel).await?;
    VerifiedUpdate::parse_for_check(
        &policy,
        &artifact,
        installed,
        Architecture::current()?,
        previous,
    )
}

// Native controller entry: every successfully seen policy, including a current
// version, gets a monotonic signed anchor. Recheck under the same update OS lock
// after network awaits so two running processes cannot silently lower it.
pub async fn check_update_for_target(
    target: &Path,
    cancel: &CancellationToken,
) -> Result<Option<VerifiedUpdate>> {
    if !cfg!(windows) {
        return Err("独立 EXE 更新目前仅支持 Windows".into());
    }
    let target = canonical_exe(target)?;
    if target != canonical_exe(&std::env::current_exe().map_err(|e| e.to_string())?)? {
        return Err("更新检查不属于当前主程序".into());
    }
    let root = root_for(&target)?;
    let path = root.join("last-policy.json");
    let previous = if path.exists() {
        Some(limited_json(&path)?)
    } else {
        None
    };
    let client = client()?;
    let policy = document(&client, POLICY_URL, 65536, cancel).await?;
    let artifact = document(&client, ARTIFACT_URL, 16384, cancel).await?;
    let result = VerifiedUpdate::parse_for_check(
        &policy,
        &artifact,
        super::build_sequence()?,
        Architecture::current()?,
        previous.as_deref(),
    )?;
    if cancel.is_cancelled() {
        return Err("更新检查已取消".into());
    }
    let verified =
        crate::policy::version::VerifiedPolicy::parse(&policy).map_err(|e| e.to_string())?;
    let _lock = UpdateLock::acquire(&root)?;
    if path.exists() {
        let previous = crate::policy::version::VerifiedPolicy::parse(&limited_json(&path)?)
            .map_err(|e| e.to_string())?;
        verified
            .accept_after(&previous)
            .map_err(|e| e.to_string())?;
    }
    let value: serde_json::Value = serde_json::from_slice(&policy).map_err(|e| e.to_string())?;
    atomic_json(&path, &value)?;
    Ok(result)
}
