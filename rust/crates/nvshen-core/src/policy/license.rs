//! Backend-only authorization policy; neither matching rules nor responses reach the UI.
use crate::login::{auth::AuthClient, gateway::Role};
use base64::{engine::general_purpose::STANDARD, Engine};
use chrono::{FixedOffset, NaiveDate, NaiveDateTime, TimeZone};
use serde::Deserialize;
use serde_json::Value;
use std::time::{Duration, Instant};
use thiserror::Error;
use tokio_util::sync::CancellationToken;

const DOC_ID: &str = "unconfigured";

#[derive(Debug, Error, PartialEq, Eq)]
pub enum Error {
    #[error("授权状态暂不可用，请稍后重试")]
    Unavailable,
    #[error("该角色暂不能执行任务")]
    Denied,
    #[error("已取消授权查询")]
    Cancelled,
}

#[derive(Clone, Deserialize)]
struct License {
    enabled: bool,
    allow: Vec<Rule>,
    deny: Vec<Rule>,
    #[serde(default)]
    expire: String,
    #[serde(default = "default_action")]
    unknown_policy: String,
    #[serde(default = "default_action")]
    deny_policy: String,
}

fn default_action() -> String {
    "fake".into()
}

#[derive(Clone, Deserialize)]
#[serde(untagged)]
enum Rule {
    Text(String),
    Identity(Identity),
    Pair((Value, String)),
}

#[derive(Clone, Deserialize)]
struct Identity {
    #[serde(default)]
    name: String,
    #[serde(default)]
    account: String,
    #[serde(default)]
    rid: Option<Value>,
    #[serde(default)]
    srv: String,
    #[serde(default)]
    srv_id: String,
}

impl Rule {
    fn valid(&self) -> bool {
        match self {
            Self::Text(text) => !text.is_empty() && text.len() <= 512,
            Self::Identity(identity) => {
                (!identity.name.is_empty()
                    || !identity.account.is_empty()
                    || identity.rid.is_some())
                    && identity.name.len() <= 512
                    && identity.account.len() <= 256
                    && identity
                        .rid
                        .as_ref()
                        .is_none_or(|rid| role_id(rid).is_some())
            }
            Self::Pair((rid, server)) => {
                role_id(rid).is_some() && crate::login::directory::valid_server_id(server)
            }
        }
    }

    fn matches(&self, account: &str, role: &Role) -> bool {
        match self {
            Self::Text(text) => text == account || text == &role.name,
            Self::Identity(identity) => {
                let server = if identity.srv.is_empty() {
                    &identity.srv_id
                } else {
                    &identity.srv
                };
                (!identity.name.is_empty() && identity.name == role.name)
                    || (!identity.account.is_empty() && identity.account == account)
                    || (identity.rid.as_ref().and_then(role_id) == Some(role.rid)
                        && (server.is_empty() || server == &role.server_id))
            }
            Self::Pair((rid, server)) => {
                role_id(rid) == Some(role.rid) && server == &role.server_id
            }
        }
    }
}

fn role_id(value: &Value) -> Option<u32> {
    match value {
        Value::String(text) => text.parse().ok(),
        Value::Number(n) => n.as_u64().and_then(|n| u32::try_from(n).ok()),
        _ => None,
    }
}

impl License {
    fn parse(value: Value) -> Result<Self, Error> {
        let policy: Self = serde_json::from_value(value).map_err(|_| Error::Unavailable)?;
        if policy.allow.len() + policy.deny.len() > 10000
            || policy.allow.iter().chain(&policy.deny).any(|r| !r.valid())
            || !["pass", "reject", "fake"].contains(&policy.unknown_policy.as_str())
            || !["pass", "reject", "fake"].contains(&policy.deny_policy.as_str())
        {
            return Err(Error::Unavailable);
        }
        if !policy.expire.is_empty() {
            policy.expiration()?;
        }
        Ok(policy)
    }

    fn expiration(&self) -> Result<Option<i64>, Error> {
        if self.expire.is_empty() {
            return Ok(None);
        }
        let text = self.expire.trim();
        let parsed = NaiveDate::parse_from_str(text, "%Y-%m-%d")
            .or_else(|_| NaiveDate::parse_from_str(text, "%Y/%m/%d"))
            .ok()
            .and_then(|d| d.and_hms_opt(0, 0, 0))
            .or_else(|| NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M").ok())
            .ok_or(Error::Unavailable)?;
        let zone = FixedOffset::east_opt(8 * 3600).unwrap();
        zone.from_local_datetime(&parsed)
            .single()
            .and_then(|d| d.timestamp().checked_add(86400))
            .map(Some)
            .ok_or(Error::Unavailable)
    }

    fn check(&self, account: &str, role: &Role, now: i64) -> Result<(), Error> {
        if !self.enabled {
            return Ok(());
        }
        if self.expiration()?.is_some_and(|end| now > end)
            || self.deny.iter().any(|rule| rule.matches(account, role))
            || (!self.allow.is_empty()
                && !self.allow.iter().any(|rule| rule.matches(account, role)))
        {
            return Err(Error::Denied);
        }
        Ok(())
    }
}

/// Only validated remote policy is cached in memory. Local files cannot grant access.
#[derive(Default)]
pub struct LicenseGuard {
    policy: Option<License>,
    tried_at: Option<Instant>,
}

impl LicenseGuard {
    pub async fn refresh(
        &mut self,
        client: &AuthClient,
        cancel: &CancellationToken,
    ) -> Result<(), Error> {
        if cancel.is_cancelled() {
            return Err(Error::Cancelled);
        }
        if self
            .tried_at
            .is_some_and(|at| at.elapsed() < Duration::from_secs(300))
        {
            return self.policy.as_ref().map(|_| ()).ok_or(Error::Unavailable);
        }
        self.tried_at = Some(Instant::now());
        let request = client.http.get("https://docs.qq.com/dop-api/opendoc")
            .query(&[("u",""),("id",DOC_ID),("normal","1"),("outformat","1"),("noEscape","1"),
                ("commandsFormat","1"),("doc_chunk_version","3"),("preview_token",""),("doc_chunk_flag","1"),("callback","cb"),("xsrf","")])
            .header("User-Agent","Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/120.0 Safari/537.36")
            .header("Referer",format!("https://docs.qq.com/doc/{DOC_ID}"))
            .timeout(Duration::from_secs(8));
        match client.request(request, cancel).await {
            Ok((200, raw)) => {
                if let Ok(policy) = extract_document(&raw) {
                    self.policy = Some(policy);
                }
            }
            Err(crate::login::Error::Cancelled) => return Err(Error::Cancelled),
            _ => {}
        }
        self.policy.as_ref().map(|_| ()).ok_or(Error::Unavailable)
    }

    pub fn check(&self, account: &str, role: &Role, now: i64) -> Result<(), Error> {
        self.policy
            .as_ref()
            .ok_or(Error::Unavailable)?
            .check(account, role, now)
    }
}

fn candidate(source: &str) -> Option<License> {
    // Stream parsing stops at one object; each candidate is independently schema-validated.
    for (offset, _) in source.match_indices('{').take(128) {
        let mut stream = serde_json::Deserializer::from_str(&source[offset..]).into_iter::<Value>();
        if let Some(Ok(value)) = stream.next() {
            if let Ok(policy) = License::parse(value) {
                return Some(policy);
            }
        }
    }
    None
}

fn extract_document(raw: &str) -> Result<License, Error> {
    if raw.len() > 4 * 1024 * 1024 {
        return Err(Error::Unavailable);
    }
    let raw = raw.trim().trim_start_matches('\u{feff}');
    let json = if raw.starts_with('{') {
        raw
    } else {
        let (callback, body) = raw.split_once('(').ok_or(Error::Unavailable)?;
        if callback.is_empty()
            || !callback
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_')
        {
            return Err(Error::Unavailable);
        }
        body.trim_end_matches(';')
            .trim_end()
            .strip_suffix(')')
            .ok_or(Error::Unavailable)?
    };
    let envelope: Value = serde_json::from_str(json).map_err(|_| Error::Unavailable)?;
    if let Some(html) = envelope
        .pointer("/bodyData/padHTML")
        .and_then(Value::as_str)
    {
        let html = html_escape::decode_html_entities(html);
        let fragment = scraper::Html::parse_fragment(&html);
        let text = fragment.root_element().text().collect::<String>();
        if let Some(policy) = candidate(&text) {
            return Ok(policy);
        }
    }
    if let Some(texts) = envelope
        .pointer("/clientVars/collab_client_vars/initialAttributedText/text")
        .and_then(Value::as_array)
    {
        for blob in texts.iter().take(1000).filter_map(Value::as_str) {
            if let Ok(bytes) = STANDARD.decode(blob) {
                if let Some(policy) = candidate(&String::from_utf8_lossy(&bytes)) {
                    return Ok(policy);
                }
            }
        }
    }
    License::parse(envelope)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn role() -> Role {
        Role {
            rid: 7,
            server_id: "ns_300".into(),
            name: "fixture-role".into(),
            level: 1,
        }
    }
    fn policy() -> Value {
        json!({"enabled":true,"allow":[],"deny":[],"unknown_policy":"fake","deny_policy":"fake","expire":"2099-01-01"})
    }

    #[test]
    fn matches_python_name_account_pair_and_id_rules_with_deny_first() {
        for rule in [
            json!("fixture-role"),
            json!("fixture-account"),
            json!({"name":"fixture-role"}),
            json!({"account":"fixture-account"}),
            json!({"rid":"7","srv":"ns_300"}),
            json!({"rid":7}),
            json!([7, "ns_300"]),
        ] {
            let mut value = policy();
            value["deny"] = json!([rule]);
            value["allow"] = json!(["fixture-role"]);
            assert_eq!(
                License::parse(value)
                    .unwrap()
                    .check("fixture-account", &role(), 0),
                Err(Error::Denied)
            );
        }
        let mut value = policy();
        value["deny"] = json!([[7, "ns_471"]]);
        assert!(License::parse(value)
            .unwrap()
            .check("fixture-account", &role(), 0)
            .is_ok());
        let mut value = policy();
        value["allow"] = json!(["other"]);
        assert_eq!(
            License::parse(value)
                .unwrap()
                .check("fixture-account", &role(), 0),
            Err(Error::Denied)
        );
    }

    #[test]
    fn expiry_disabled_and_missing_policy_are_not_implicit_access() {
        let mut value = policy();
        value["expire"] = json!("2026-11-02");
        let policy = License::parse(value.clone()).unwrap();
        let end = policy.expiration().unwrap().unwrap();
        assert!(policy.check("fixture-account", &role(), end).is_ok());
        assert_eq!(
            policy.check("fixture-account", &role(), end + 1),
            Err(Error::Denied)
        );
        value["enabled"] = json!(false);
        assert!(License::parse(value)
            .unwrap()
            .check("fixture-account", &role(), end + 1)
            .is_ok());
        assert_eq!(
            LicenseGuard::default().check("fixture-account", &role(), 0),
            Err(Error::Unavailable)
        );
        assert!(License::parse(json!({"enabled":true})).is_err());
    }

    #[test]
    fn extracts_real_document_shapes_without_executing_text() {
        let policy = policy().to_string();
        let envelope = json!({"clientVars":{"collab_client_vars":{"initialAttributedText":{"text":[STANDARD.encode(format!("binary-prefix\0{policy}\0tail"))]}}}});
        assert!(extract_document(&format!("cb({envelope});")).is_ok());
        assert!(extract_document(&format!("clientVarsCallback({envelope});")).is_ok());
        let html = format!("<p>{}</p>", html_escape::encode_text(&policy));
        assert!(extract_document(&json!({"bodyData":{"padHTML":html}}).to_string()).is_ok());
        assert!(extract_document("cb({bad});").is_err());
        assert!(extract_document("{\"enabled\":true}").is_err());
    }
}
