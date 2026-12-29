//! Each-open cloud check. No password, successful unlock or document is persisted.
use super::{domain::Identity, Error, Result};
use base64::Engine;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;
const MAX_RESPONSE: usize = 1024 * 1024;
const DOC: &str = "unconfigured";
struct Life {
    identity: Identity,
    nonce: crate::assets::SessionNonce,
    cancel: CancellationToken,
    open: uuid::Uuid,
}
pub(crate) struct Window(Arc<Life>);
#[derive(Clone)]
pub(crate) struct Grant(Arc<Life>);
impl Window {
    pub(crate) fn begin(identity: Identity, nonce: crate::assets::SessionNonce) -> Result<Self> {
        identity.validate()?;
        Ok(Self(Arc::new(Life {
            identity,
            nonce,
            cancel: CancellationToken::new(),
            open: uuid::Uuid::new_v4(),
        })))
    }
    pub(crate) fn cancel(&self) {
        self.0.cancel.cancel();
    }
    pub(crate) async fn verify(&self, attempt: String) -> Result<Grant> {
        let attempt = Zeroizing::new(attempt);
        if attempt.is_empty() || attempt.chars().count() > 256 || self.0.cancel.is_cancelled() {
            return Err(Error::Access);
        }
        // This call always fetches. Previous success never provides an offline fallback.
        let expected = tokio::select! {biased;_=self.0.cancel.cancelled()=>return Err(Error::Cancelled),v=fetch_password()=>v?};
        if !same_password(&attempt, &expected) || self.0.cancel.is_cancelled() {
            return Err(Error::Access);
        }
        Ok(Grant(self.0.clone()))
    }
    #[cfg(test)]
    pub(crate) fn test_grant(&self) -> Grant {
        Grant(self.0.clone())
    }
}
impl Drop for Window {
    fn drop(&mut self) {
        self.0.cancel.cancel();
    }
}
impl Grant {
    pub(crate) fn current(
        &self,
        identity: &Identity,
        nonce: crate::assets::SessionNonce,
    ) -> Result<()> {
        if self.0.cancel.is_cancelled()
            || &self.0.identity != identity
            || self.0.nonce != nonce
            || self.0.open.is_nil()
        {
            return Err(Error::Access);
        }
        Ok(())
    }
}
fn same_password(first: &str, second: &str) -> bool {
    let a = Sha256::digest(first.as_bytes());
    let b = Sha256::digest(second.as_bytes());
    a.iter()
        .zip(b)
        .fold(0u8, |different, (a, b)| different | (a ^ b))
        == 0
}
pub(crate) fn parse_password(text: &str, title: &str) -> Result<Zeroizing<String>> {
    let normalized = Zeroizing::new(text.replace("\r\n", "\n").replace('\r', "\n"));
    let lines: Vec<_> = normalized
        .lines()
        .map(|line| line.trim().trim_start_matches('\u{feff}'))
        .filter(|line| {
            !line.is_empty()
                && line.chars().any(|c| !c.is_control())
                && *line != title
                && *line != "星神穿戴密码"
        })
        .collect();
    if lines.iter().any(|line| line.chars().any(char::is_control)) {
        return Err(Error::Access);
    }
    let body = Zeroizing::new(lines.join("\n"));
    let password = if body.starts_with('{') {
        let value: Value = serde_json::from_str(&body).map_err(|_| Error::Access)?;
        if !value.is_object() || value.get("enabled").is_some_and(|value| value != true) {
            return Err(Error::Access);
        }
        value["password"].as_str().ok_or(Error::Access)?.to_string()
    } else if lines.len() == 1 {
        let line = lines[0];
        let assigned = regex::Regex::new(r"(?i)^(?:password|密码|星神穿戴密码)\s*[:=：]\s*(.+)$")
            .map_err(|_| Error::Access)?;
        let value = assigned
            .captures(line)
            .and_then(|v| v.get(1))
            .map_or(line, |v| v.as_str())
            .trim();
        if value.starts_with('"') {
            serde_json::from_str::<String>(value).map_err(|_| Error::Access)?
        } else {
            value.into()
        }
    } else {
        return Err(Error::Access);
    };
    if password.is_empty()
        || password.chars().count() > 256
        || password.chars().any(char::is_control)
    {
        return Err(Error::Access);
    }
    Ok(Zeroizing::new(password))
}
fn varint(raw: &[u8], pos: &mut usize) -> Result<u64> {
    let mut value = 0u64;
    for shift in (0..70).step_by(7) {
        let byte = *raw.get(*pos).ok_or(Error::Access)?;
        *pos += 1;
        if shift == 63 && byte > 1 {
            return Err(Error::Access);
        }
        value |= u64::from(byte & 127) << shift;
        if byte & 128 == 0 {
            return Ok(value);
        }
    }
    Err(Error::Access)
}
fn fields(raw: &[u8]) -> Result<Vec<(u64, u8, &[u8])>> {
    if raw.len() > MAX_RESPONSE {
        return Err(Error::Access);
    }
    let mut pos = 0usize;
    let mut out = Vec::new();
    while pos < raw.len() {
        let tag = varint(raw, &mut pos)?;
        let number = tag >> 3;
        let wire = (tag & 7) as u8;
        if number == 0 || out.len() > 65536 {
            return Err(Error::Access);
        }
        let start = pos;
        let end = match wire {
            0 => {
                varint(raw, &mut pos)?;
                pos
            }
            1 => pos.checked_add(8).ok_or(Error::Access)?,
            2 => {
                let len = usize::try_from(varint(raw, &mut pos)?).map_err(|_| Error::Access)?;
                let begin = pos;
                let end = pos.checked_add(len).ok_or(Error::Access)?;
                if end > raw.len() {
                    return Err(Error::Access);
                }
                out.push((number, wire, &raw[begin..end]));
                pos = end;
                continue;
            }
            5 => pos.checked_add(4).ok_or(Error::Access)?,
            _ => return Err(Error::Access),
        };
        if end > raw.len() {
            return Err(Error::Access);
        }
        out.push((number, wire, &raw[start..end]));
        pos = end;
    }
    Ok(out)
}
fn one<'a>(rows: &[(u64, u8, &'a [u8])], number: u64, wire: u8) -> Result<&'a [u8]> {
    let found: Vec<_> = rows.iter().filter(|row| row.0 == number).collect();
    if found.len() != 1 || found[0].1 != wire {
        return Err(Error::Access);
    }
    Ok(found[0].2)
}
fn numeric(raw: &[u8]) -> Result<u64> {
    let mut pos = 0;
    let value = varint(raw, &mut pos)?;
    if pos != raw.len() {
        return Err(Error::Access);
    }
    Ok(value)
}
pub(crate) fn document_text(payload: &Value) -> Result<(Zeroizing<String>, String)> {
    let vars = &payload["clientVars"];
    let title = vars["title"]
        .as_str()
        .or_else(|| payload["bodyData"]["initialTitle"].as_str())
        .unwrap_or("")
        .to_string();
    let chunks = vars["collab_client_vars"]["initialAttributedText"]["text"]
        .as_array()
        .ok_or(Error::Access)?;
    if !(1..=16).contains(&chunks.len()) {
        return Err(Error::Access);
    }
    let mut texts = Vec::new();
    for chunk in chunks {
        let chunk = chunk
            .as_str()
            .filter(|v| v.len() <= MAX_RESPONSE)
            .ok_or(Error::Access)?;
        let raw = Zeroizing::new(
            base64::engine::general_purpose::STANDARD
                .decode(chunk)
                .map_err(|_| Error::Access)?,
        );
        let envelope = fields(&raw)?;
        let document = fields(one(&envelope, 1, 2)?)?;
        if numeric(one(&document, 1, 0)?)? != 1 {
            return Err(Error::Access);
        }
        for (_, wire, raw_node) in document.iter().filter(|row| row.0 == 2) {
            if *wire != 2 {
                return Err(Error::Access);
            }
            let node = fields(raw_node)?;
            let kinds: Vec<_> = node.iter().filter(|row| row.0 == 1).collect();
            if kinds.len() > 1 || kinds.first().is_some_and(|row| row.1 != 0) {
                return Err(Error::Access);
            }
            let kind = match kinds.first() {
                Some(row) => numeric(row.2)?,
                None => 0,
            };
            if kind == 1 && node.iter().any(|row| row.0 == 6) {
                let text = fields(one(&node, 6, 2)?)?;
                let values: Vec<_> = text.iter().filter(|row| row.0 == 1).collect();
                if values.len() > 1 || values.first().is_some_and(|row| row.1 != 2) {
                    return Err(Error::Access);
                }
                texts.push(
                    String::from_utf8(values.first().map_or(&[][..], |row| row.2).to_vec())
                        .map_err(|_| Error::Access)?,
                );
            }
        }
    }
    if texts.is_empty() || texts.iter().map(String::len).sum::<usize>() > 65536 {
        return Err(Error::Access);
    }
    Ok((Zeroizing::new(texts.join("\n")), title))
}
async fn fetch_password() -> Result<Zeroizing<String>> {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| Error::Access)?
        .as_nanos();
    let url=format!("https://docs.qq.com/dop-api/opendoc?u=&id={DOC}&normal=1&outformat=1&noEscape=1&commandsFormat=1&doc_chunk_version=3&preview_token=&doc_chunk_flag=1&callback=cb&xsrf=&_t={nanos}");
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(8))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|_| Error::Access)?;
    let mut response = client
        .get(url)
        .header("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64)")
        .header("Referer", format!("https://docs.qq.com/doc/{DOC}"))
        .header("Accept", "application/json,*/*")
        .header("Cache-Control", "no-cache, no-store")
        .send()
        .await
        .map_err(|_| Error::Access)?;
    if !response.status().is_success()
        || response
            .content_length()
            .is_some_and(|v| v > MAX_RESPONSE as u64)
    {
        return Err(Error::Access);
    }
    let mut bytes = Zeroizing::new(Vec::new());
    while let Some(chunk) = response.chunk().await.map_err(|_| Error::Access)? {
        if bytes.len() + chunk.len() > MAX_RESPONSE {
            return Err(Error::Access);
        }
        bytes.extend_from_slice(&chunk);
    }
    let text = std::str::from_utf8(&bytes)
        .map_err(|_| Error::Access)?
        .trim();
    let text = if let Some(inner) = text.strip_prefix("cb(") {
        inner
            .strip_suffix(";")
            .unwrap_or(inner)
            .strip_suffix(')')
            .ok_or(Error::Access)?
    } else {
        text
    };
    let payload: Value = serde_json::from_str(text).map_err(|_| Error::Access)?;
    let (body, title) = document_text(&payload)?;
    parse_password(&body, &title)
}

#[path = "access_public.rs"]
mod access_public;
