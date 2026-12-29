use base64::{engine::general_purpose::STANDARD, Engine};
use ed25519_dalek::{pkcs8::DecodePublicKey, Signature, VerifyingKey};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{future::Future, time::Duration};
use thiserror::Error;
use zeroize::Zeroizing;

use crate::login::{auth::AuthClient, Error as LoginError};
use tokio_util::sync::CancellationToken;

const PUBLIC_KEY: &str = "-----BEGIN PUBLIC KEY-----\nMCowBQYDK2VwAyEAHcapp0CtZbvlRUjHGp4anr/QK2vjY8QxOU45KzRNxUc=\n-----END PUBLIC KEY-----";
const POLICY_URL: &str = "https://github.com/scxshhree/nvshen-daily-releases/releases/latest/download/update-policy.json";

fn policy_client() -> Result<&'static reqwest::Client, String> {
    static CLIENT: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();
    if let Some(client) = CLIENT.get() {
        return Ok(client);
    }
    let client = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(6))
        .timeout(Duration::from_secs(20))
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            let url = attempt.url();
            if attempt.previous().len() >= 5
                || url.scheme() != "https"
                || !url.username().is_empty()
                || url.password().is_some()
                || ![
                    "github.com",
                    "release-assets.githubusercontent.com",
                    "objects.githubusercontent.com",
                ]
                .contains(&url.host_str().unwrap_or(""))
            {
                attempt.error("update redirect rejected")
            } else {
                attempt.follow()
            }
        }))
        .build()
        .map_err(|_| "版本服务连接失败".to_owned())?;
    let _ = CLIENT.set(client);
    CLIENT.get().ok_or_else(|| "版本服务连接失败".to_owned())
}

async fn retry_public_get<T, F>(
    cancel: &CancellationToken,
    mut send: impl FnMut() -> F,
) -> Result<T, LoginError>
where
    F: Future<Output = Result<T, LoginError>>,
{
    if cancel.is_cancelled() {
        return Err(LoginError::Cancelled);
    }
    tokio::select! {
        biased;
        _ = cancel.cancelled() => Err(LoginError::Cancelled),
        result = tokio::time::timeout(Duration::from_secs(25), async {
            match send().await {
                Err(LoginError::Network | LoginError::Timeout) => {
                    tokio::time::sleep(Duration::from_millis(250)).await;
                    send().await
                }
                result => result,
            }
        }) => result.map_err(|_| LoginError::Timeout)?,
    }
}

async fn public_policy_get(
    client: &AuthClient,
    http: &reqwest::Client,
    url: &str,
    cancel: &CancellationToken,
) -> Result<(u16, Zeroizing<String>), LoginError> {
    // Anonymous GET only. Never reuse a previous policy or retry validation failures.
    retry_public_get(cancel, || {
        client.request(
            http.get(url).header("User-Agent", "NvshenDaily-Tauri/0.2.0"),
            cancel,
        )
    })
    .await
}

#[cfg(any(target_os = "android", test))]
async fn mobile_login_policy<F>(
    cancel: &CancellationToken,
    request: F,
    accept: impl FnOnce(&[u8]) -> Result<VerifiedPolicy, String>,
    offline: impl FnOnce() -> Result<VerifiedPolicy, String>,
) -> Result<VerifiedPolicy, String>
where
    F: Future<Output = Result<(u16, Zeroizing<String>), LoginError>>,
{
    if cancel.is_cancelled() { return Err(LoginError::Cancelled.to_string()); }
    let result = tokio::select! {
        biased;
        _ = cancel.cancelled() => return Err(LoginError::Cancelled.to_string()),
        result = tokio::time::timeout(Duration::from_secs(4), request) =>
            result.unwrap_or(Err(LoginError::Timeout)),
    };
    if cancel.is_cancelled() { return Err(LoginError::Cancelled.to_string()); }
    match result {
        Ok((200, raw)) => accept(raw.as_bytes()),
        Ok((404 | 408 | 429 | 500..=599, _))
            | Err(LoginError::Network | LoginError::Timeout) => offline(),
        Ok((status, _)) => Err(format!("Android 版本服务返回 HTTP {status}，未登录")),
        Err(error) => Err(policy_fetch_error(error, "Android 版本策略")),
    }
}

pub async fn fetch(client: &AuthClient, cancel: &CancellationToken) -> Result<VerifiedPolicy, String> {

    // Reuse TLS connections, never a previous document or signature decision.
    let redirect_client = policy_client()?;

    #[cfg(target_os = "android")]
    {
        static LOGIN_CHECK: std::sync::OnceLock<tokio::sync::Mutex<()>> = std::sync::OnceLock::new();
        let check = LOGIN_CHECK.get_or_init(|| tokio::sync::Mutex::new(()));
        let _check = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(LoginError::Cancelled.to_string()),
            guard = check.lock() => guard,
        };
        if cancel.is_cancelled() { return Err(LoginError::Cancelled.to_string()); }
        if let Some(policy) = crate::updater::android::recent_login_policy()? {
            return Ok(policy);
        }
        return mobile_login_policy(cancel, public_policy_get(
            client, redirect_client, crate::updater::android::POLICY_URL, cancel,
        ), crate::updater::android::accept_login_policy,
           crate::updater::android::offline_login_policy).await;
    }

    #[cfg(not(target_os = "android"))]
    {
    let (status, raw) = public_policy_get(client, redirect_client, POLICY_URL, cancel)
        .await
        .map_err(|error| policy_fetch_error(error, "共用版本策略"))?;

    if status != 200 {
        return Err(format!("版本服务返回 HTTP {status}，未登录"));
    }
    VerifiedPolicy::parse(raw.as_bytes()).map_err(|error| error.to_string())
    }
}

fn policy_fetch_error(error: LoginError, policy: &str) -> String {
    let detail = match error {
        LoginError::Network => "连接失败",
        LoginError::Timeout => "请求超时",
        LoginError::InvalidResponse => "响应不完整",
        error => return error.to_string(),
    };
    format!("{policy}{detail}，未登录")
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum Error {
    #[error("版本策略无效")]
    Invalid,
    #[error("版本签名校验失败")]
    Signature,
    #[error("版本策略早于已验证策略，请重试")]
    Stale,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub schema: u8,
    pub product: String,
    pub version: String,
    pub build: String,
    pub sequence: u64,
    pub size: u64,
    pub sha256: String,
    pub url: String,
    pub notes: String,
    pub published_at: u64,
    pub signature: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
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

/// Construction requires both the release signature and the enclosing policy signature.
#[derive(Clone, Debug)]
pub struct VerifiedPolicy(Policy, Option<AndroidBinding>);

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct AndroidBinding {
    pub(crate) package_name: String,
    pub(crate) architecture: String,
    pub(crate) version_code: u64,
}

impl VerifiedPolicy {
    pub fn parse(raw: &[u8]) -> Result<Self, Error> {
        if raw.len() > 65536 {
            return Err(Error::Invalid);
        }
        let raw = raw.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(raw);
        let policy: Policy = serde_json::from_slice(raw).map_err(|_| Error::Invalid)?;
        if policy.schema != 1
            || policy.product != "nvshen-daily"
            || policy.revision == 0
            || policy.minimum_sequence > policy.release.sequence
        {
            return Err(Error::Invalid);
        }
        verify_manifest(&policy.release)?;
        verify_signature(&serde_json::to_value(&policy).map_err(|_| Error::Invalid)?)?;
        Ok(Self(policy, None))
    }

    #[cfg(any(target_os = "android", test))]
    pub(crate) fn parse_android(
        raw: &[u8], package: &str, architecture: &str, key: &VerifyingKey,
    ) -> Result<Self, Error> {
        if raw.len() > 65536 {
            return Err(Error::Invalid);
        }
        let mut value: Value = serde_json::from_slice(raw).map_err(|_| Error::Invalid)?;
        verify_signed_value(&value, key)?;
        let target = value.as_object_mut().and_then(|value| value.remove("android"))
            .ok_or(Error::Invalid)?;
        let binding: AndroidBinding = serde_json::from_value(target).map_err(|_| Error::Invalid)?;
        let policy: Policy = serde_json::from_value(value).map_err(|_| Error::Invalid)?;
        if policy.schema != 1 || policy.product != "nvshen-daily" || policy.revision == 0
            || policy.minimum_sequence > policy.release.sequence || policy.allow_rollback
            || binding.package_name != package || binding.architecture != architecture
            || !(1..=2_100_000_000).contains(&binding.version_code)
        {
            return Err(Error::Invalid);
        }
        verify_manifest_with_key(&policy.release, key)?;
        Ok(Self(policy, Some(binding)))
    }

    pub fn requires_update(&self, current: u64) -> bool {
        current < self.0.minimum_sequence
            || self.0.allow_rollback && current != self.0.release.sequence
    }

    pub fn update_available(&self, current: u64) -> bool {
        self.0.release.sequence > current || self.requires_update(current)
    }
    pub fn release(&self) -> &Manifest {
        &self.0.release
    }
    pub fn revision(&self) -> u64 {
        self.0.revision
    }
    #[cfg(any(target_os = "android", test))]
    pub(crate) fn android_binding(&self) -> &AndroidBinding {
        self.1.as_ref().expect("verified Android policy")
    }
    #[cfg(any(target_os = "android", test))]
    pub(crate) fn minimum_sequence(&self) -> u64 {
        self.0.minimum_sequence
    }
    pub fn permits_downgrade(&self, release: &Manifest) -> bool {
        self.0.allow_rollback && self.0.release == *release
    }

    pub fn accept_after(&self, previous: &Self) -> Result<(), Error> {
        match (&self.1, &previous.1) {
            // A first Android release supersedes the legacy shared login policy.
            (Some(_), None) => return Ok(()),
            (None, Some(_)) => return Err(Error::Stale),
            (Some(next), Some(old)) => {
                let release = &self.0.release;
                let prior = &previous.0.release;
                if next.package_name != old.package_name || next.architecture != old.architecture
                    || next.version_code < old.version_code || release.sequence < prior.sequence
                    || (next.version_code == old.version_code) != (release.sequence == prior.sequence)
                    || next.version_code == old.version_code
                        && (release.sha256 != prior.sha256 || release.size != prior.size)
                {
                    return Err(Error::Stale);
                }
            }
            (None, None) => (),
        }
        if self.0.revision < previous.0.revision
            || self.0.revision == previous.0.revision
                && (self.0 != previous.0 || self.1 != previous.1)
        {
            return Err(Error::Stale);
        }
        Ok(())
    }

    pub fn encoded(&self) -> Result<Vec<u8>, Error> {
        let mut value = serde_json::to_value(&self.0).map_err(|_| Error::Invalid)?;
        if let Some(binding) = &self.1 {
            value.as_object_mut().ok_or(Error::Invalid)?.insert(
                "android".into(), serde_json::to_value(binding).map_err(|_| Error::Invalid)?,
            );
        }
        serde_json::to_vec(&value).map_err(|_| Error::Invalid)
    }
}

pub fn verify_manifest(value: &Manifest) -> Result<(), Error> {
    verify_manifest_with_key(value, &release_key()?)
}

fn verify_manifest_with_key(value: &Manifest, key: &VerifyingKey) -> Result<(), Error> {
    if value.schema != 1
        || value.product != "nvshen-daily"
        || value.sequence == 0
        || value.published_at == 0
        || value.size == 0
        || value.size > 200 * 1024 * 1024
        || [
            &value.version,
            &value.build,
            &value.sha256,
            &value.url,
            &value.signature,
        ]
        .iter()
        .any(|s| s.is_empty() || s.chars().count() > 4096)
        || value.sha256.len() != 64
        || !value
            .sha256
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        || value.notes.chars().count() > 16000
    {
        return Err(Error::Invalid);
    }
    verify_signed_value(&serde_json::to_value(value).map_err(|_| Error::Invalid)?, key)
}

fn verify_signature(value: &Value) -> Result<(), Error> {
    verify_signed_value(value, &release_key()?)
}

pub(crate) fn release_key() -> Result<VerifyingKey, Error> {
    VerifyingKey::from_public_key_pem(PUBLIC_KEY).map_err(|_| Error::Signature)
}

fn verify_signed_value(value: &Value, key: &VerifyingKey) -> Result<(), Error> {
    let signature = value
        .get("signature")
        .and_then(Value::as_str)
        .ok_or(Error::Signature)?;
    let bytes = STANDARD.decode(signature).map_err(|_| Error::Signature)?;
    let signature = Signature::from_slice(&bytes).map_err(|_| Error::Signature)?;
    key.verify_strict(&canonical(value)?, &signature)
        .map_err(|_| Error::Signature)
}

pub fn canonical(value: &Value) -> Result<Vec<u8>, Error> {
    fn append(value: &Value, output: &mut String) -> Result<(), Error> {
        match value {
            Value::Object(object) => {
                output.push('{');
                let sorted: std::collections::BTreeMap<_, _> = object.iter().collect();
                for (index, (key, value)) in sorted.into_iter().enumerate() {
                    if index > 0 {
                        output.push(',');
                    }
                    output.push_str(&serde_json::to_string(key).map_err(|_| Error::Invalid)?);
                    output.push(':');
                    append(value, output)?;
                }
                output.push('}');
            }
            Value::Array(array) => {
                output.push('[');
                for (index, value) in array.iter().enumerate() {
                    if index > 0 {
                        output.push(',');
                    }
                    append(value, output)?;
                }
                output.push(']');
            }
            _ => output.push_str(&serde_json::to_string(value).map_err(|_| Error::Invalid)?),
        }
        Ok(())
    }
    let mut value = value.clone();
    value
        .as_object_mut()
        .ok_or(Error::Invalid)?
        .remove("signature");
    let mut text = String::new();
    append(&value, &mut text)?;
    Ok(text.into_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn android_login_timeout_uses_verified_policy_within_four_seconds() {
        let start = tokio::time::Instant::now();
        let policy = mobile_login_policy(&CancellationToken::new(), std::future::pending(),
            |_| panic!("no network document"),
            || VerifiedPolicy::parse(&published()).map_err(|error| error.to_string())).await.unwrap();
        assert_eq!(start.elapsed(), Duration::from_secs(4));
        assert!(policy.requires_update(202611021601));
        assert!(!policy.requires_update(202611021602));
    }

    #[tokio::test]
    async fn android_login_only_transport_and_temporary_http_use_offline_policy() {
        for reply in [Err(LoginError::Network), Err(LoginError::Timeout),
            Ok((404, Zeroizing::new(String::new()))), Ok((429, Zeroizing::new(String::new()))),
            Ok((503, Zeroizing::new(String::new())))] {
            let result = mobile_login_policy(&CancellationToken::new(), std::future::ready(reply),
                |_| panic!("no usable network document"),
                || VerifiedPolicy::parse(&published()).map_err(|error| error.to_string())).await;
            assert!(result.is_ok());
        }
        for reply in [Err(LoginError::InvalidResponse), Err(LoginError::Cancelled),
            Err(LoginError::AccountSource(crate::accounts::Error::Changed)),
            Ok((403, Zeroizing::new(String::new())))] {
            let result = mobile_login_policy(&CancellationToken::new(), std::future::ready(reply),
                |_| panic!("no usable network document"),
                || panic!("a permanent error cannot use fallback")).await;
            assert!(result.is_err());
        }
    }

    #[tokio::test]
    async fn android_login_invalid_signature_and_cancel_never_use_fallback() {
        let stop = CancellationToken::new();
        let result = mobile_login_policy(&stop,
            std::future::ready(Ok((200, Zeroizing::new("{}".into())))),
            |raw| VerifiedPolicy::parse(raw).map_err(|error| error.to_string()),
            || panic!("a received invalid document cannot use fallback")).await;
        assert!(result.is_err());
        stop.cancel();
        assert!(mobile_login_policy(&stop, std::future::pending(),
            |_| panic!("cancelled"), || panic!("cancelled")).await.is_err());
    }

    #[tokio::test(start_paused = true)]
    async fn public_get_retries_transient_transport_once() {
        for first in [LoginError::Network, LoginError::Timeout] {
            let stop = CancellationToken::new();
            let mut replies = [Err(first), Ok(200)].into_iter();
            assert_eq!(retry_public_get(&stop, || std::future::ready(replies.next().unwrap())).await, Ok(200));
            assert!(replies.next().is_none());
        }
        let stop = CancellationToken::new();
        let mut replies = [Err::<u16, _>(LoginError::Network), Err(LoginError::Network)].into_iter();
        assert_eq!(retry_public_get(&stop, || std::future::ready(replies.next().unwrap())).await, Err(LoginError::Network));
        assert!(replies.next().is_none());
    }

    #[tokio::test(start_paused = true)]
    async fn public_get_never_replays_http_or_permanent_failure() {
        let stop = CancellationToken::new();
        for response in [Ok(404), Ok(503), Err(LoginError::InvalidResponse), Err(LoginError::AdmittedSource("changed".into()))] {
            let mut replies = [response].into_iter();
            let result = retry_public_get(&stop, || std::future::ready(replies.next().unwrap())).await;
            assert!(matches!(result, Ok(404 | 503) | Err(LoginError::InvalidResponse | LoginError::AdmittedSource(_))));
            assert!(replies.next().is_none());
        }
    }

    #[tokio::test(start_paused = true)]
    async fn public_get_cancel_and_deadline_bound_retries() {
        let stop = CancellationToken::new();
        let pending = retry_public_get(&stop, || {
            stop.cancel();
            std::future::ready(Err::<u16, _>(LoginError::Network))
        });
        let start = tokio::time::Instant::now();
        assert_eq!(pending.await, Err(LoginError::Cancelled));
        assert_eq!(start.elapsed(), Duration::ZERO);
        let stop = CancellationToken::new();
        assert_eq!(retry_public_get(&stop, std::future::pending::<Result<u16, LoginError>>).await, Err(LoginError::Timeout));
        assert_eq!(start.elapsed(), Duration::from_secs(25));
    }

    #[tokio::test]
    async fn repeated_checks_share_only_the_http_client() {
        let first = policy_client().unwrap();
        let next = policy_client().unwrap();
        assert!(std::ptr::eq(first, next));
        let good = published();
        assert!(VerifiedPolicy::parse(&good).is_ok());
        let mut changed: Value = serde_json::from_slice(&good).unwrap();
        changed["minimum_sequence"] = serde_json::json!(1);
        assert!(VerifiedPolicy::parse(&serde_json::to_vec(&changed).unwrap()).is_err());
    }

    fn published() -> Vec<u8> {
        include_bytes!("../../../../data/published-update-policy.json").to_vec()
    }

    #[test]
    fn verifies_existing_python_signed_publication_and_minimum() {
        let policy = VerifiedPolicy::parse(&published()).unwrap();
        assert_eq!(policy.release().sequence, 202611021602);
        assert!(policy.requires_update(202611021601));
        assert!(!policy.requires_update(202611021602));
        assert!(!policy.requires_update(202611021603));
        assert!(!policy.permits_downgrade(policy.release()));
        assert!(policy.accept_after(&policy).is_ok());
        assert!(VerifiedPolicy::parse(&policy.encoded().unwrap()).is_ok());
    }

    #[test]
    fn nested_and_outer_tampering_and_extra_fields_are_rejected() {
        for (pointer, value) in [
            ("/minimum_sequence", serde_json::json!(0)),
            ("/allow_rollback", serde_json::json!(true)),
            (
                "/release/url",
                serde_json::json!("https://example.invalid/evil.exe"),
            ),
            ("/release/size", serde_json::json!(1)),
            ("/schema", serde_json::json!(true)),
            ("/revision", serde_json::json!(1.0)),
        ] {
            let mut policy: Value = serde_json::from_slice(&published()).unwrap();
            *policy.pointer_mut(pointer).unwrap() = value;
            assert!(
                VerifiedPolicy::parse(&serde_json::to_vec(&policy).unwrap()).is_err(),
                "{pointer}"
            );
        }
        let mut policy: Value = serde_json::from_slice(&published()).unwrap();
        policy["extra"] = serde_json::json!(true);
        assert!(VerifiedPolicy::parse(&serde_json::to_vec(&policy).unwrap()).is_err());
    }

    #[test]
    fn canonical_is_python_compatible_and_keeps_nested_signatures() {
        let value = serde_json::json!({"signature":"outer","z":[1,"中文\n"],"a":{"signature":"inner","b":true}});
        assert_eq!(
            String::from_utf8(canonical(&value).unwrap()).unwrap(),
            "{\"a\":{\"b\":true,\"signature\":\"inner\"},\"z\":[1,\"中文\\n\"]}"
        );
    }
}
