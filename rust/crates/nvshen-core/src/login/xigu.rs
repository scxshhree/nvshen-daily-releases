//! MCH SDK login used by com.game.nns.xigu. Channel keys are imported locally.
use super::{auth::AuthClient, Credentials, Error};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    io::{Read, Seek},
    path::Path,
};
use tokio_util::sync::CancellationToken;
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

#[path = "xigu_apk.rs"]
mod apk;

pub const PROFILE_FILE: &str = "xigu-sdk-v1.protected";
pub const MAX_APK_BYTES: u64 = 1024 * 1024 * 1024;
const MAX_PROFILE_BYTES: usize = 64 * 1024;
const SDK_ORIGIN: &str = "https://sdk.hdsedjem.com";
const PROFILE_ERROR: &str = "渠道配置无效，请重新导入女神魅之章渠道包";

#[derive(Deserialize, Serialize, Zeroize, ZeroizeOnDrop)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    game_id: String,
    game_appid: String,
    game_name: String,
    access_key: String,
    game_url: String,
    promote_id: String,
    promote_account: String,
    device_name: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    pub game_name: String,
    pub channel: super::Channel,
}

fn text(value: &serde_json::Value, key: &str) -> Result<String, String> {
    value
        .get(key)
        .and_then(|value| match value {
            serde_json::Value::String(value) => Some(value.clone()),
            serde_json::Value::Number(value) if value.is_u64() => Some(value.to_string()),
            _ => None,
        })
        .ok_or_else(|| PROFILE_ERROR.to_owned())
}

impl Profile {
    fn validate(&self) -> Result<(), String> {
        let origin = reqwest::Url::parse(&self.game_url).map_err(|_| PROFILE_ERROR)?;
        if origin.as_str().trim_end_matches('/') != SDK_ORIGIN
            || !origin.username().is_empty()
            || origin.password().is_some()
            || self.game_id.is_empty()
            || self.game_id.len() > 32
            || !self.game_id.bytes().all(|c| c.is_ascii_digit())
            || self.game_appid.is_empty()
            || self.game_appid.len() > 128
            || !self
                .game_appid
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
            || self.access_key.is_empty()
            || self.access_key.len() > 512
            || self.game_name.is_empty()
            || self.game_name.len() > 256
            || self.promote_id.len() > 128
            || self.promote_account.len() > 256
            || self.device_name.len() > 128
            || [
                &self.access_key,
                &self.game_name,
                &self.promote_id,
                &self.promote_account,
                &self.device_name,
            ]
            .iter()
            .any(|value| value.chars().any(char::is_control))
        {
            return Err(PROFILE_ERROR.into());
        }
        Ok(())
    }

    pub fn from_apk(mut input: impl Read + Seek) -> Result<Self, String> {
        let length = input
            .seek(std::io::SeekFrom::End(0))
            .map_err(|_| PROFILE_ERROR)?;
        if length == 0 || length > MAX_APK_BYTES {
            return Err(PROFILE_ERROR.into());
        }
        input.rewind().map_err(|_| PROFILE_ERROR)?;
        let mut archive = zip::ZipArchive::new(input).map_err(|_| PROFILE_ERROR)?;
        if archive.len() > 100_000 || archive.by_name("AndroidManifest.xml").is_err() {
            return Err(PROFILE_ERROR.into());
        }
        let config = {
            let mut file = archive
                .by_name("assets/config.txt")
                .map_err(|_| PROFILE_ERROR)?;
            if file.size() > MAX_PROFILE_BYTES as u64 {
                return Err(PROFILE_ERROR.into());
            }
            let mut bytes = Zeroizing::new(Vec::new());
            file.by_ref()
                .take(MAX_PROFILE_BYTES as u64 + 1)
                .read_to_end(&mut bytes)
                .map_err(|_| PROFILE_ERROR)?;
            if bytes.len() > MAX_PROFILE_BYTES {
                return Err(PROFILE_ERROR.into());
            }
            crate::settings::strict_config_object(&bytes).map_err(|_| PROFILE_ERROR)?
        };
        let directory = archive.central_directory_start();
        let extras = apk::channel_values(archive.into_inner(), directory)?;
        let profile = Self {
            game_id: text(&config, "game_id")?,
            game_appid: extras
                .get("game_appid")
                .cloned()
                .filter(|value| !value.is_empty())
                .unwrap_or(text(&config, "game_appid")?),
            game_name: text(&config, "game_name")?,
            access_key: text(&config, "access_key")?,
            game_url: text(&config, "game_url")?,
            promote_id: extras.get("channel").cloned().unwrap_or_default(),
            promote_account: extras.get("promote_account").cloned().unwrap_or_default(),
            device_name: text(&config, "devicename")?,
        };
        profile.validate()?;
        Ok(profile)
    }

    pub fn summary(&self) -> Summary {
        Summary {
            game_name: self.game_name.clone(),
            channel: super::Channel::Xigu,
        }
    }

    pub fn install(&self, data: &Path) -> Result<Summary, String> {
        self.validate()?;
        crate::accounts::no_redirect(data).map_err(|_| PROFILE_ERROR)?;
        let path = data.join(PROFILE_FILE);
        crate::accounts::no_redirect(&path).map_err(|_| PROFILE_ERROR)?;
        let raw = Zeroizing::new(serde_json::to_vec(self).map_err(|_| PROFILE_ERROR)?);
        let protected = crate::credentials::protect(&raw).map_err(|_| PROFILE_ERROR)?;
        let mut temporary = tempfile::NamedTempFile::new_in(data).map_err(|_| PROFILE_ERROR)?;
        use std::io::Write;
        temporary
            .write_all(protected.as_bytes())
            .map_err(|_| PROFILE_ERROR)?;
        temporary.as_file().sync_all().map_err(|_| PROFILE_ERROR)?;
        crate::accounts::no_redirect(&path).map_err(|_| PROFILE_ERROR)?;
        temporary.persist(&path).map_err(|_| PROFILE_ERROR)?;
        Ok(self.summary())
    }

    pub(crate) fn load(data: &Path) -> Result<Self, Error> {
        let path = data.join(PROFILE_FILE);
        crate::accounts::no_redirect(&path).map_err(|_| Error::ChannelProfileInvalid)?;
        let file = match fs::File::open(path) {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Err(Error::ChannelProfileMissing)
            }
            Err(_) => return Err(Error::ChannelProfileInvalid),
        };
        if !file
            .metadata()
            .map_err(|_| Error::ChannelProfileInvalid)?
            .is_file()
        {
            return Err(Error::ChannelProfileInvalid);
        }
        let mut cipher = String::new();
        file.take(MAX_PROFILE_BYTES as u64 + 1)
            .read_to_string(&mut cipher)
            .map_err(|_| Error::ChannelProfileInvalid)?;
        if cipher.len() > MAX_PROFILE_BYTES {
            return Err(Error::ChannelProfileInvalid);
        }
        let raw =
            crate::credentials::unprotect(&cipher).map_err(|_| Error::ChannelProfileInvalid)?;
        Self::from_plain(&raw).map_err(|_| Error::ChannelProfileInvalid)
    }

    fn from_plain(raw: &[u8]) -> Result<Self, String> {
        let value = crate::settings::strict_config_object(raw).map_err(|_| PROFILE_ERROR)?;
        let profile: Self = serde_json::from_value(value).map_err(|_| PROFILE_ERROR)?;
        profile.validate()?;
        Ok(profile)
    }

    fn login_body(&self, account: &str, password: &str) -> Zeroizing<String> {
        let equipment = super::fingerprint(account).idfa;
        let mut values = BTreeMap::from([
            ("account", account),
            ("password", password),
            ("sdk_version", "1"),
            ("game_id", self.game_id.as_str()),
            ("game_appid", self.game_appid.as_str()),
            ("game_name", self.game_name.as_str()),
            ("promote_id", self.promote_id.as_str()),
            ("promote_account", self.promote_account.as_str()),
            ("device_name", self.device_name.as_str()),
            ("equipment_num", equipment.as_str()),
        ]);
        // SDK RequestParamUtil sorts field names, signs concatenated values,
        // then sends the UTF-8 JSON document as a raw Base64 request body.
        let joined = Zeroizing::new(values.values().copied().collect::<String>());
        let signed = Zeroizing::new(format!(
            "{}{}",
            joined.trim_matches(|c: char| c <= ' '),
            self.access_key
        ));
        let signature = super::md5(signed.as_bytes());
        values.insert("md5_sign", signature.as_str());
        let json =
            Zeroizing::new(serde_json::to_vec(&values).expect("SDK fields are UTF-8 strings"));
        Zeroizing::new(STANDARD.encode(json.as_slice()))
    }
}

pub(crate) fn capture(
    cipher: &[u8],
    vault: &mut crate::migration::SecretVault,
) -> Result<(), String> {
    let cipher = std::str::from_utf8(cipher).map_err(|_| PROFILE_ERROR)?;
    vault.capture_validated(cipher, |raw| Profile::from_plain(raw).map(|_| ()))
}

pub(crate) fn restore(
    cipher: &[u8],
    vault: &crate::migration::SecretVault,
) -> Result<Vec<u8>, String> {
    let cipher = std::str::from_utf8(cipher).map_err(|_| PROFILE_ERROR)?;
    Profile::from_plain(vault.plain(cipher)?)?;
    Ok(vault.reprotect(cipher)?.into_bytes())
}

fn credentials(raw: &str) -> Result<Credentials, Error> {
    if raw.len() > 1024 * 1024 {
        return Err(Error::InvalidResponse);
    }
    let encoded = Zeroizing::new(
        raw.bytes()
            .filter(|byte| !byte.is_ascii_whitespace())
            .collect::<Vec<_>>(),
    );
    let decoded = Zeroizing::new(
        STANDARD
            .decode(encoded.as_slice())
            .map_err(|_| Error::InvalidResponse)?,
    );
    let response: serde_json::Value =
        serde_json::from_slice(&decoded).map_err(|_| Error::InvalidResponse)?;
    let code = response
        .get("code")
        .and_then(serde_json::Value::as_u64)
        .ok_or(Error::InvalidResponse)?;
    if code != 200 {
        return Err(Error::Rejected);
    }
    let data = response
        .get("data")
        .and_then(serde_json::Value::as_object)
        .ok_or(Error::InvalidResponse)?;
    // SDK small accounts issue a distinct ticket through their own selector.
    // A main-account ticket must never silently select a different identity.
    let small = match data.get("is_open_small_account") {
        None => 0,
        Some(serde_json::Value::Number(value)) => value.as_u64().ok_or(Error::InvalidResponse)?,
        Some(serde_json::Value::String(value)) => {
            value.parse::<u64>().map_err(|_| Error::InvalidResponse)?
        }
        _ => return Err(Error::InvalidResponse),
    };
    if small != 0 {
        return Err(Error::ChannelSmallAccount);
    }
    let uid = data
        .get("user_id")
        .and_then(|value| match value {
            serde_json::Value::String(value) => Some(value.clone()),
            serde_json::Value::Number(value) if value.is_u64() => Some(value.to_string()),
            _ => None,
        })
        .ok_or(Error::InvalidCredentials)?;
    let token = data
        .get("token")
        .and_then(serde_json::Value::as_str)
        .ok_or(Error::InvalidCredentials)?;
    if !super::valid_secret(&uid) || ["0", "none", "null"].contains(&uid.to_lowercase().as_str()) {
        return Err(Error::InvalidCredentials);
    }
    // The shipped GameSdkActivity emits xigu_<uid>#<sdk-token>#xigu_<uid>##.
    // Lua uses the third field for the game gateway, not the SDK access token.
    let game_uid = format!("xigu_{uid}");
    let mut credentials = Credentials::new(game_uid.clone(), game_uid, token.into(), false)?;
    credentials.xigu_confirmed = true;
    Ok(credentials)
}

impl AuthClient {
    pub(super) async fn xigu(
        &self,
        account: &str,
        password: &str,
        cancel: &CancellationToken,
    ) -> Result<Credentials, Error> {
        self.check_account_source()?;
        let root = match &self.account_guard {
            Some(guard) => guard
                .data_directory()
                .map_err(Error::AccountSource)?
                .to_path_buf(),
            None => self
                .sdk_root
                .read()
                .map_err(|_| Error::ChannelProfileInvalid)?
                .clone()
                .ok_or(Error::ChannelProfileMissing)?,
        };
        let profile = Profile::load(&root)?;
        self.xigu_at(&profile, account, password, SDK_ORIGIN, cancel)
            .await
    }

    async fn xigu_at(
        &self,
        profile: &Profile,
        account: &str,
        password: &str,
        origin: &str,
        cancel: &CancellationToken,
    ) -> Result<Credentials, Error> {
        let body = profile.login_body(account, password);
        let request = self
            .http
            .post(format!("{origin}/sdk/User/user_login"))
            .header("Content-Type", "text/plain; charset=UTF-8")
            .body(body.as_bytes().to_vec());
        let (status, raw) = self.request(request, cancel).await?;
        if status != 200 {
            return Err(Error::Http(status));
        }
        credentials(&raw)
    }
}

#[cfg(test)]
#[path = "xigu_tests.rs"]
mod tests;
