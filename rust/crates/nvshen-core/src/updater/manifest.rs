use super::*;
use crate::policy::version::{Manifest, VerifiedPolicy};
use base64::{engine::general_purpose::STANDARD, Engine};
use ed25519_dalek::{pkcs8::DecodePublicKey, Signature, VerifyingKey};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub enum Architecture {
    #[serde(rename = "x86_64")]
    X86_64,
    #[serde(rename = "aarch64")]
    Aarch64,
    #[serde(rename = "x86")]
    X86,
}
impl Architecture {
    pub fn current() -> Result<Self> {
        match std::env::consts::ARCH {
            "x86_64" => Ok(Self::X86_64),
            "aarch64" => Ok(Self::Aarch64),
            "x86" => Ok(Self::X86),
            _ => Err("当前架构不支持 Windows EXE 更新".into()),
        }
    }
    fn machine(self) -> u16 {
        match self {
            Self::X86_64 => 0x8664,
            Self::Aarch64 => 0xaa64,
            Self::X86 => 0x14c,
        }
    }
    pub(super) fn check_pe(self, path: &Path) -> Result<()> {
        use std::io::{Seek, SeekFrom};
        no_redirect(path)?;
        let mut file = File::open(path).map_err(|e| e.to_string())?;
        let size = file.metadata().map_err(|e| e.to_string())?.len();
        let mut dos = [0; 64];
        file.read_exact(&mut dos)
            .map_err(|_| "更新包不是完整 PE 文件")?;
        if &dos[..2] != b"MZ" {
            return Err("更新包不是 Windows EXE".into());
        }
        let offset = u32::from_le_bytes(dos[60..64].try_into().map_err(|_| "PE 偏移无效")?) as u64;
        if offset < 64 || offset.checked_add(26).is_none_or(|end| end > size) {
            return Err("PE 头超出更新包范围".into());
        }
        file.seek(SeekFrom::Start(offset))
            .map_err(|e| e.to_string())?;
        let mut pe = [0; 26];
        file.read_exact(&mut pe).map_err(|_| "更新包 PE 头不完整")?;
        let machine = u16::from_le_bytes([pe[4], pe[5]]);
        let characteristics = u16::from_le_bytes([pe[22], pe[23]]);
        let optional_size = u16::from_le_bytes([pe[20], pe[21]]) as u64;
        let magic = u16::from_le_bytes([pe[24], pe[25]]);
        if &pe[..4] != b"PE\0\0"
            || machine != self.machine()
            || characteristics & 0x2002 != 0x0002
            || optional_size < 2
            || offset
                .checked_add(24 + optional_size)
                .is_none_or(|end| end > size)
            || magic != if self == Self::X86 { 0x10b } else { 0x20b }
        {
            return Err("更新包架构或可执行文件类型不匹配".into());
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Artifact {
    schema: u8,
    product: String,
    runtime: String,
    platform: String,
    architecture: Architecture,
    sequence: u64,
    release_sha256: String,
    signature: String,
}
#[derive(Clone, Debug)]
pub struct VerifiedUpdate {
    pub(super) policy: serde_json::Value,
    pub(super) artifact: Artifact,
    pub(super) android_version_code: Option<u64>,
    pub(super) release: Manifest,
    pub(super) installed_sequence: u64,
    pub(super) revision: u64,
    minimum_sequence: u64,
    allow_rollback: bool,
}
impl VerifiedUpdate {
    /// Both documents must be signed by the existing release key. The artifact
    /// adds a signed Tauri/runtime/architecture binding to the legacy policy.
    pub fn parse(
        policy: &[u8],
        artifact: &[u8],
        installed: u64,
        architecture: Architecture,
        previous: Option<&[u8]>,
    ) -> Result<Self> {
        let verified = VerifiedPolicy::parse(policy).map_err(|e| e.to_string())?;
        if let Some(previous) = previous {
            let previous = VerifiedPolicy::parse(previous).map_err(|e| e.to_string())?;
            verified
                .accept_after(&previous)
                .map_err(|e| e.to_string())?;
        }
        let key = VerifyingKey::from_public_key_pem(PUBLIC_KEY).map_err(|e| e.to_string())?;
        Self::parse_inner(policy, artifact, installed, architecture, &key)
    }
    pub fn manifest(&self) -> &Manifest {
        &self.release
    }
    pub fn architecture(&self) -> Architecture {
        self.artifact.architecture
    }
    pub fn policy_revision(&self) -> u64 {
        self.revision
    }
    pub fn android_version_code(&self) -> Option<u64> {
        self.android_version_code
    }
    /// Display facts projected from the same already-verified signed policy.
    /// These getters never grant a download, install or login admission.
    pub fn required(&self) -> bool {
        self.installed_sequence < self.minimum_sequence
            || self.allow_rollback && self.installed_sequence != self.release.sequence
    }
    pub fn rollback(&self) -> bool {
        self.allow_rollback && self.release.sequence < self.installed_sequence
    }
    pub fn minimum_sequence(&self) -> u64 { self.minimum_sequence }
    pub fn allows_rollback(&self) -> bool { self.allow_rollback }
    fn parse_inner(policy:&[u8],artifact:&[u8],installed:u64,architecture:Architecture,key:&VerifyingKey)->Result<Self> {
        Self::parse_inner_checked(policy,artifact,installed,architecture,key,false)
    }
    fn parse_inner_checked(
        policy: &[u8],
        artifact: &[u8],
        installed: u64,
        architecture: Architecture,
        key: &VerifyingKey,
        allow_current:bool,
    ) -> Result<Self> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Policy {
            schema: u8,
            product: String,
            revision: u64,
            minimum_sequence: u64,
            allow_rollback: bool,
            release: Manifest,
            signature: String,
        }
        if policy.len() > 65536 || artifact.len() > 16384 {
            return Err("更新清单过大".into());
        }
        let policy_value: serde_json::Value =
            serde_json::from_slice(policy).map_err(|e| e.to_string())?;
        let parsed: Policy =
            serde_json::from_value(policy_value.clone()).map_err(|e| e.to_string())?;
        verify_signature(&policy_value, key)?;
        verify_signature(
            &serde_json::to_value(&parsed.release).map_err(|e| e.to_string())?,
            key,
        )?;
        if parsed.schema != 1
            || parsed.product != "nvshen-daily"
            || parsed.revision == 0
            || parsed.minimum_sequence > parsed.release.sequence
            || parsed.signature.is_empty()
            || installed == 0
            || (installed == parsed.release.sequence && !allow_current)
            || parsed.release.sequence < installed && !parsed.allow_rollback
        {
            return Err("更新版本或回退许可不匹配".into());
        }
        let release = &parsed.release;
        if release.schema != 1
            || release.product != "nvshen-daily"
            || release.sequence == 0
            || release.published_at == 0
            || release.size == 0
            || release.size > 200 * 1024 * 1024
            || release.sha256.len() != 64
            || !release
                .sha256
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            || [
                &release.version,
                &release.build,
                &release.url,
                &release.signature,
            ]
            .iter()
            .any(|s| s.is_empty() || s.len() > 4096)
            || release.notes.len() > 64000
        {
            return Err("更新包清单无效".into());
        }
        trusted_url(&release.url, true)?;
        let artifact_value: serde_json::Value =
            serde_json::from_slice(artifact).map_err(|e| e.to_string())?;
        verify_signature(&artifact_value, key)?;
        let artifact: Artifact =
            serde_json::from_value(artifact_value).map_err(|e| e.to_string())?;
        if artifact.schema != 1
            || artifact.product != "nvshen-daily"
            || artifact.runtime != "tauri-2"
            || artifact.platform != "windows"
            || artifact.architecture != architecture
            || artifact.sequence != release.sequence
            || artifact.release_sha256 != release.sha256
        {
            return Err("更新包的 Tauri 类型、版本或架构不匹配".into());
        }
        Ok(Self {
            policy: policy_value,
            artifact,
            android_version_code: None,
            release: parsed.release,
            installed_sequence: installed,
            revision: parsed.revision,
            minimum_sequence: parsed.minimum_sequence,
            allow_rollback: parsed.allow_rollback,
        })
    }
// Add inside manifest.rs's existing impl VerifiedUpdate. The call to
// parse_inner_checked below needs the two narrow structural edits in PATCHES.md.
pub fn parse_for_check(
    policy: &[u8],
    artifact: &[u8],
    installed: u64,
    architecture: Architecture,
    previous: Option<&[u8]>,
) -> Result<Option<Self>> {
    let verified = VerifiedPolicy::parse(policy).map_err(|e| e.to_string())?;
    if let Some(previous) = previous {
        verified
            .accept_after(&VerifiedPolicy::parse(previous).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
    }
    let key = VerifyingKey::from_public_key_pem(PUBLIC_KEY).map_err(|e| e.to_string())?;
    let update = Self::parse_inner_checked(policy, artifact, installed, architecture, &key, true)?;
    Ok(if update.release.sequence == installed {
        None
    } else {
        Some(update)
    })
}

#[cfg(test)]
pub(super) fn fixture_for_check(
    policy: &[u8],
    artifact: &[u8],
    installed: u64,
    architecture: Architecture,
    key: &VerifyingKey,
) -> Result<Option<Self>> {
    let update = Self::parse_inner_checked(policy, artifact, installed, architecture, key, true)?;
    Ok(if update.release.sequence == installed {
        None
    } else {
        Some(update)
    })
}

    pub(super) fn replay(&self) -> Result<Self> {
        Self::parse(
            &serde_json::to_vec(&self.policy).map_err(|e| e.to_string())?,
            &serde_json::to_vec(&self.artifact).map_err(|e| e.to_string())?,
            self.installed_sequence,
            self.architecture(),
            None,
        )
    }
    #[cfg(test)]
    pub(super) fn fixture_parse(
        policy: &[u8],
        artifact: &[u8],
        installed: u64,
        architecture: Architecture,
        key: &VerifyingKey,
    ) -> Result<Self> {
        Self::parse_inner(policy, artifact, installed, architecture, key)
    }
}
#[cfg(any(target_os = "android", test))]
impl VerifiedUpdate {
    pub(super) fn from_android(
        policy: &VerifiedPolicy, installed_sequence: u64, architecture: Architecture,
    ) -> Result<Self> {
        let release = policy.release().clone();
        Ok(Self {
            policy: serde_json::from_slice(&policy.encoded().map_err(|error| error.to_string())?)
                .map_err(|error| error.to_string())?,
            artifact: Artifact {
                schema: 1,
                product: "nvshen-daily".into(),
                runtime: "tauri-2".into(),
                platform: "android".into(),
                architecture,
                sequence: release.sequence,
                release_sha256: release.sha256.clone(),
                signature: String::new(),
            },
            android_version_code: Some(policy.android_binding().version_code),
            release,
            installed_sequence,
            revision: policy.revision(),
            minimum_sequence: policy.minimum_sequence(),
            allow_rollback: false,
        })
    }
}
fn verify_signature(value: &serde_json::Value, key: &VerifyingKey) -> Result<()> {
    let signature = value
        .get("signature")
        .and_then(serde_json::Value::as_str)
        .ok_or("更新签名缺失")?;
    let bytes = STANDARD.decode(signature).map_err(|_| "更新签名编码无效")?;
    let signature = Signature::from_slice(&bytes).map_err(|_| "更新签名长度无效")?;
    let bytes = crate::policy::version::canonical(value).map_err(|e| e.to_string())?;
    key.verify_strict(&bytes, &signature)
        .map_err(|_| "更新签名校验失败".into())
}
pub(super) fn trusted_url(value: &str, initial: bool) -> Result<reqwest::Url> {
    let url = reqwest::Url::parse(value).map_err(|_| "更新地址无效")?;
    let allowed = if initial {
        url.host_str() == Some("github.com")
            && url
                .path()
                .starts_with("/scxshhree/nvshen-daily-releases/releases/download/")
    } else {
        matches!(
            url.host_str(),
            Some(
                "github.com"
                    | "release-assets.githubusercontent.com"
                    | "objects.githubusercontent.com"
            )
        )
    };
    if !allowed
        || url.scheme() != "https"
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some_and(|port| port != 443)
        || url.fragment().is_some()
    {
        return Err("更新地址不属于固定发行源".into());
    }
    Ok(url)
}
