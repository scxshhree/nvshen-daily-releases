use super::{fingerprint, validate_input, Channel, Credentials, Error};
use aes::cipher::{block_padding::Pkcs7, BlockDecryptMut, BlockEncryptMut, KeyInit};
use base64::{engine::general_purpose::STANDARD, Engine};
use reqwest::{Client, RequestBuilder, Response};
use serde::Serialize;
use serde_json::Value;
use std::{sync::Arc, time::Duration};
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

const COMMUNITY_SDK_CONFIGURED: bool = false;
const KEY: &[u8; 16] = b"demo-key-offline";
const MAX_RESPONSE: usize = 4 * 1024 * 1024;
const H365_HOSTS: &[&str] = &[
    "https://api.zuczxt.cn",
    "https://api.bjoewz.cn",
    "https://api.iqie.top",
    "https://api.h365.games",
];

#[derive(Clone)]
pub(crate) struct AdmittedSourceGuard(Arc<AdmittedSource>);

struct AdmittedSource {
    original: crate::tasks::ExecutionAdmission,
    prepared: crate::economic_callers::dispatch_plan::read_admission::PreparedRead,
    cancel: CancellationToken,
}

impl AdmittedSourceGuard {
    #[cfg(all(test, windows))]
    pub(crate) fn queue_fixture(
        original: crate::tasks::ExecutionAdmission,
        prepared: crate::economic_callers::dispatch_plan::read_admission::PreparedRead,
        cancel: CancellationToken,
    ) -> Result<Self, String> {
        Self::new(original, prepared, cancel)
    }

    pub(in crate::login) fn new(
        original: crate::tasks::ExecutionAdmission,
        prepared: crate::economic_callers::dispatch_plan::read_admission::PreparedRead,
        cancel: CancellationToken,
    ) -> Result<Self, String> {
        if prepared.entry() != crate::dispatch_plan::Entry::Maintenance
            || prepared.retained_plan().caretaker_owner().is_some()
            || prepared.read_check().is_some()
            || prepared.account_guard().is_none()
        {
            return Err("托管探测必须保留未预约的原维护和账号选择".into());
        }
        let guard = Self(Arc::new(AdmittedSource { original, prepared, cancel }));
        guard.recheck()?;
        Ok(guard)
    }

    pub(crate) fn recheck(&self) -> Result<(), String> {
        if self.is_cancelled() {
            return Err("托管探测已取消".into());
        }
        self.0.prepared.check_new_work()?;
        self.0.prepared.recheck_for(
            &self.0.original,
            self.0.prepared.account(),
            self.0.prepared.channel(),
            self.0.prepared.role(),
        )?;
        self.0.prepared.public_preflight()?;
        if self.is_cancelled() {
            return Err("托管探测已取消".into());
        }
        Ok(())
    }

    pub(crate) fn is_cancelled(&self) -> bool {
        self.0.cancel.is_cancelled()
    }

    pub(crate) fn recheck_account(
        &self,
        account_guard: &crate::accounts::AccountGuard,
    ) -> Result<(), String> {
        self.recheck()?;
        match self.0.prepared.account_guard() {
            Some(original) if original.same(account_guard) => Ok(()),
            _ => Err("托管探测没有保留原账号库选择".into()),
        }
    }

    pub(in crate::login) fn require_original(
        &self,
        account: &str,
        channel: &str,
        role: &crate::login::gateway::Role,
        account_guard: Option<&crate::accounts::AccountGuard>,
    ) -> Result<(), String> {
        self.recheck_account(account_guard.ok_or("托管探测没有保留原账号库选择")?)?;
        self.0.prepared
            .recheck_for(&self.0.original, account, channel, role)
    }
}

pub struct AuthClient {
    pub(crate) http: Client,
    pub(super) account_guard: Option<crate::accounts::AccountGuard>,
    source_guard: Option<AdmittedSourceGuard>,
    pub(super) sdk_root: Arc<std::sync::RwLock<Option<std::path::PathBuf>>>,
    #[cfg(all(test, windows))]
    scripted: Option<scripted::Transport>,
    #[cfg(all(test, windows))]
    origin_staged: Option<origin_staged::Transport>,
}

#[cfg(all(test, windows))]
#[path = "auth_scripted.rs"]
pub(crate) mod scripted;

#[cfg(all(test, windows))]
#[path = "auth_origin_staged.rs"]
pub(crate) mod origin_staged;

impl AuthClient {
    pub fn new() -> Result<Self, Error> {
        let http = Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(6))
            .timeout(Duration::from_secs(20))
            .gzip(true)
            .build()
            .map_err(|_| Error::Network)?;
        Ok(Self {
            http,
            account_guard: None,
            source_guard: None,
            sdk_root: Arc::new(std::sync::RwLock::new(None)),
            #[cfg(all(test, windows))]
            scripted: None,
            #[cfg(all(test, windows))]
            origin_staged: None,
        })
    }

    pub(crate) fn for_account(
        &self,
        account_guard: Option<crate::accounts::AccountGuard>,
    ) -> Self {
        Self {
            http: self.http.clone(),
            account_guard,
            source_guard: self.source_guard.clone(),
            sdk_root: self.sdk_root.clone(),
            #[cfg(all(test, windows))]
            scripted: self.scripted.clone(),
            #[cfg(all(test, windows))]
            origin_staged: self.origin_staged.clone(),
        }
    }

    pub(in crate::login) fn for_admitted_account(
        &self,
        account_guard: Option<crate::accounts::AccountGuard>,
        source_guard: Option<AdmittedSourceGuard>,
    ) -> Self {
        let mut client = self.for_account(account_guard);
        client.source_guard = source_guard;
        client
    }

    pub(super) fn check_account_source(&self) -> Result<(), Error> {
        self.account_guard.as_ref().map_or(Ok(()), |guard| {
            guard.recheck().map_err(Error::AccountSource)
        })?;
        self.source_guard
            .as_ref()
            .map_or(Ok(()), |guard| guard.recheck().map_err(Error::AdmittedSource))
    }

    pub async fn authenticate(
        &self,
        account: &str,
        password: &str,
        channel: Channel,
        cancel: &CancellationToken,
    ) -> Result<Credentials, Error> {
        validate_input(account, password)?;
        if cancel.is_cancelled() {
            return Err(Error::Cancelled);
        }
        if !cfg!(test) && !COMMUNITY_SDK_CONFIGURED {
            return Err(Error::CommunityBuild);
        }
        if channel == Channel::Xigu {
            self.xigu(account, password, cancel).await
        } else if channel == Channel::H365 {
            self.h365(account, password, cancel).await
        } else {
            self.plus18(account, password, cancel).await
        }
    }

    async fn plus18(
        &self,
        account: &str,
        password: &str,
        cancel: &CancellationToken,
    ) -> Result<Credentials, Error> {
        let plain = login_plain(account, password)?;
        let blob = Zeroizing::new(encrypt(&plain));
        let millis = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|_| Error::InvalidInput)?
            .as_millis();
        let t = make_t(millis)?;
        let r = rand::random_range(10000..20000).to_string();
        let signature = sha1(format!("{r}{t}"));
        let request = self
            .http
            .post("https://tcgap.nszsapi.top/api/user/login")
            .query(&[
                ("r", r.as_str()),
                ("t", t.as_str()),
                ("s", signature.as_str()),
            ])
            .header("User-Agent", "okhttp/3.8.0")
            .header("pf", "0")
            .header("Game-App-Ver", "3.0.0")
            .header("Game-App-Name", "NSZS")
            .header("fp", fingerprint(account).idfa)
            .header("ckid", "0")
            .header("Cache-Control", "no-cache")
            .form(&[("data", blob.as_str())]);
        let (status, raw) = self.request(request, cancel).await?;
        if status != 200 {
            return Err(Error::Http(status));
        }
        plus18_credentials(&raw)
    }

    async fn h365(
        &self,
        account: &str,
        password: &str,
        cancel: &CancellationToken,
    ) -> Result<Credentials, Error> {
        let mut last = Error::Network;
        for host in H365_HOSTS {
            let request = self.http.post(format!("{host}/api/v1/user/login"))
                .header("User-Agent", "okhttp/4.9.0")
                .json(&serde_json::json!({"userEmail":account,"password":password,"merchantId":"BOYU","serviceId":"GDZ"}));
            let (status, raw) = match self.request(request, cancel).await {
                Ok(result) => result,
                Err(error @ (Error::Network | Error::Timeout | Error::Certificate)) => {
                    last = error;
                    continue;
                }
                Err(error) => return Err(error),
            };
            // A responding authority's rejection is final, not a reason to send the password elsewhere.
            if status != 200 && status != 201 {
                return Err(Error::Http(status));
            }
            let envelope: Value = serde_json::from_str(&raw).map_err(|_| Error::InvalidResponse)?;
            let token = Zeroizing::new(
                envelope
                    .get("data")
                    .and_then(Value::as_str)
                    .filter(|v| super::valid_secret(v))
                    .ok_or(Error::Rejected)?
                    .to_owned(),
            );
            let request = self
                .http
                .get(format!("{host}/api/v1/user/get-user-info"))
                .query(&[("merchantId", "BOYU"), ("serviceId", "GDZ")])
                .header("User-Agent", "okhttp/4.9.0")
                .bearer_auth(token.as_str());
            let (status, raw) = self.request(request, cancel).await?;
            if status != 200 {
                return Err(Error::Http(status));
            }
            let info: Value = serde_json::from_str(&raw).map_err(|_| Error::InvalidResponse)?;
            if info.get("code").and_then(Value::as_i64) != Some(0) {
                return Err(Error::Rejected);
            }
            let uid = info
                .pointer("/data/uuid")
                .and_then(Value::as_str)
                .ok_or(Error::InvalidCredentials)?;
            return Credentials::new(uid.into(), token.to_string(), token.to_string(), true);
        }
        Err(last)
    }

    pub(crate) async fn request(
        &self,
        request: RequestBuilder,
        cancel: &CancellationToken,
    ) -> Result<(u16, Zeroizing<String>), Error> {
        self.check_account_source()?;
        let result = async {
            #[cfg(all(test, windows))]
            if let Some(staged) = &self.origin_staged {
                return staged.request(request, cancel).await;
            }
            #[cfg(all(test, windows))]
            if let Some(scripted) = &self.scripted {
                return scripted.request(request, cancel);
            }
            tokio::select! {
                biased;
                _ = cancel.cancelled() => Err(Error::Cancelled),
                result = tokio::time::timeout(Duration::from_secs(25), async {
                    let response = request.send().await.map_err(http_error)?;
                    self.check_account_source()?;
                    limited_body(response, self).await
                }) => result.map_err(|_| Error::Timeout)?,
            }
        }
        .await;
        self.check_account_source()?;
        result
    }
}

fn http_error(error: reqwest::Error) -> Error {
    if error.is_timeout() {
        Error::Timeout
    } else if error.is_decode() || error.is_body() {
        Error::InvalidResponse
    } else {
        Error::Network
    }
}

async fn limited_body(
    mut response: Response,
    client: &AuthClient,
) -> Result<(u16, Zeroizing<String>), Error> {
    let status = response.status().as_u16();
    if response
        .content_length()
        .is_some_and(|size| size > MAX_RESPONSE as u64)
    {
        return Err(Error::InvalidResponse);
    }
    let mut body = Zeroizing::new(Vec::new());
    loop {
        client.check_account_source()?;
        let chunk = response.chunk().await.map_err(http_error);
        client.check_account_source()?;
        let Some(chunk) = chunk? else {
            break;
        };
        if body.len() + chunk.len() > MAX_RESPONSE {
            return Err(Error::InvalidResponse);
        }
        body.extend_from_slice(&chunk);
    }
    let text = std::str::from_utf8(&body).map_err(|_| Error::InvalidResponse)?;
    Ok((status, Zeroizing::new(text.to_owned())))
}

pub fn make_t(millis: u128) -> Result<String, Error> {
    let m = format!("{millis:013}");
    if m.len() != 13 {
        return Err(Error::InvalidInput);
    }
    Ok(format!("{}{}{}", &m[10..13], &m[5..10], &m[1..5]))
}

fn sha1(value: impl AsRef<[u8]>) -> String {
    use sha1::{Digest, Sha1};
    format!("{:x}", Sha1::digest(value.as_ref()))
}

#[derive(Serialize)]
struct Plus18Plain<'a> {
    password: &'a str,
    pf: &'static str,
    app_ver: &'static str,
    app_id: &'static str,
    username: &'a str,
}

pub fn login_plain<'a>(account: &'a str, password: &'a str) -> Result<Zeroizing<String>, Error> {
    validate_input(account, password)?;
    serde_json::to_string(&Plus18Plain {
        password,
        pf: "0",
        app_ver: "3.0.0",
        app_id: "160031",
        username: account,
    })
    .map(Zeroizing::new)
    .map_err(|_| Error::InvalidInput)
}

pub fn encrypt(plain: &str) -> String {
    STANDARD.encode(
        ecb::Encryptor::<aes::Aes128>::new(KEY.into())
            .encrypt_padded_vec_mut::<Pkcs7>(plain.as_bytes()),
    )
}

pub fn decrypt(blob: &str) -> Result<Zeroizing<String>, Error> {
    if blob.len() > MAX_RESPONSE {
        return Err(Error::InvalidResponse);
    }
    let encrypted = Zeroizing::new(STANDARD.decode(blob).map_err(|_| Error::InvalidResponse)?);
    let plain = Zeroizing::new(
        ecb::Decryptor::<aes::Aes128>::new(KEY.into())
            .decrypt_padded_vec_mut::<Pkcs7>(&encrypted)
            .map_err(|_| Error::InvalidResponse)?,
    );
    String::from_utf8(plain.to_vec())
        .map(Zeroizing::new)
        .map_err(|_| Error::InvalidResponse)
}

fn plus18_credentials(raw: &str) -> Result<Credentials, Error> {
    let envelope: Value = serde_json::from_str(raw).map_err(|_| Error::InvalidResponse)?;
    if envelope.get("result") != Some(&Value::Bool(true)) {
        return Err(Error::Rejected);
    }
    let plain = decrypt(
        envelope
            .get("data")
            .and_then(Value::as_str)
            .ok_or(Error::InvalidResponse)?,
    )?;
    let info: Value = serde_json::from_str(&plain).map_err(|_| Error::InvalidResponse)?;
    let uid = match info.get("user_id") {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Number(number)) if number.as_u64().is_some_and(|n| n > 0) => number.to_string(),
        _ => return Err(Error::InvalidCredentials),
    };
    let code = info
        .get("code")
        .and_then(Value::as_str)
        .ok_or(Error::InvalidCredentials)?;
    let token = info
        .get("token")
        .and_then(Value::as_str)
        .ok_or(Error::InvalidCredentials)?;
    Credentials::new(uid, code.into(), token.into(), false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encrypted_envelope_validates_all_credentials_and_hides_rejections() {
        for uid in [serde_json::json!(42), serde_json::json!("opaque-uuid")] {
            let plain =
                serde_json::json!({"user_id":uid,"code":"fixture-code","token":"fixture-token"})
                    .to_string();
            let raw = serde_json::json!({"result":true,"data":encrypt(&plain)}).to_string();
            assert!(plus18_credentials(&raw).is_ok());
        }
        for uid in [
            serde_json::json!(true),
            serde_json::json!(0),
            serde_json::json!(-1),
            serde_json::json!(1.5),
        ] {
            let raw = serde_json::json!({"result":true,"data":encrypt(&serde_json::json!({"user_id":uid,"code":"a","token":"b"}).to_string())}).to_string();
            assert!(matches!(
                plus18_credentials(&raw),
                Err(Error::InvalidCredentials)
            ));
        }
        let error = plus18_credentials(r#"{"result":false,"message":"private-password"}"#)
            .err()
            .unwrap();
        assert!(!error.to_string().contains("private"));
        assert!(!format!("{error:?}").contains("private"));
    }

    #[test]
    fn crypto_rejects_bad_padding_and_time_overflow() {
        for raw in ["", "!", "AA==", "AAAAAAAAAAAAAAAAAAAAAA=="] {
            assert!(decrypt(raw).is_err());
        }
        assert!(make_t(10000000000000).is_err());
        assert_eq!(
            decrypt(&encrypt("测试\"\\内容")).unwrap().as_str(),
            "测试\"\\内容"
        );
    }

    #[tokio::test]
    async fn cancellation_precedes_network() {
        let cancel = CancellationToken::new();
        cancel.cancel();
        assert!(matches!(
            AuthClient::new()
                .unwrap()
                .authenticate("fixture", "secret", Channel::H365, &cancel)
                .await,
            Err(Error::Cancelled)
        ));
    }

    #[tokio::test]
    async fn http_does_not_follow_redirects_or_accept_truncated_bodies() {
        use tokio::{
            io::{AsyncReadExt, AsyncWriteExt},
            net::TcpListener,
        };
        for response in [
            "HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:1/private\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            "HTTP/1.1 200 OK\r\nContent-Length: 1000\r\nConnection: close\r\n\r\n{}",
            "HTTP/1.1 200 OK\r\nContent-Length: 4194305\r\nConnection: close\r\n\r\n",
        ] {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let url = format!("http://{}/",listener.local_addr().unwrap());
            let server = tokio::spawn(async move {
                let (mut stream,_) = listener.accept().await.unwrap();
                let mut header = Vec::new();
                while !header.ends_with(b"\r\n\r\n") { header.push(stream.read_u8().await.unwrap()); }
                stream.write_all(response.as_bytes()).await.unwrap();
            });
            let client = AuthClient::new().unwrap();
            let result = client.request(client.http.get(url),&CancellationToken::new()).await;
            if response.contains("302 Found") { assert_eq!(result.unwrap().0,302); }
            else { assert!(result.is_err()); }
            server.await.unwrap();
        }
    }
}
