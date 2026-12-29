use super::{auth::AuthClient, Channel, Credentials, Error};
use crate::literal::{parse_table, Value};
use serde::Serialize;
use std::{
    collections::{BTreeMap, HashSet},
    net::IpAddr,
    time::Duration,
};
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

const WEB_HOSTS: &[&str] = &[
    "http://api.ybwk.xyz",
    "http://api.ruianbazhen.mobi",
    "http://159.138.24.187:8010",
    "http://121.91.171.186:8010",
    "http://124.70.211.11:8010",
];

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Server {
    pub id: String,
    pub host: IpAddr,
    pub port: u16,
    pub name: String,
}

pub struct Directory {
    pub servers: BTreeMap<String, Server>,
    pub(crate) origin: String,
    pub(crate) salt: Zeroizing<String>,
    pub identity_mode: IdentityMode,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IdentityMode {
    MappedIdentity,
    H365DirectToken,
    XiguSdkToken,
}

pub fn valid_server_id(value: &str) -> bool {
    let Some((prefix, number)) = value.split_once('_') else {
        return false;
    };
    !prefix.is_empty()
        && prefix.as_bytes()[0].is_ascii_lowercase()
        && prefix
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        && !number.is_empty()
        && number.as_bytes()[0] != b'0'
        && number.bytes().all(|b| b.is_ascii_digit())
        && value.len() <= 128
}

pub fn server_directory(body: &str) -> Result<BTreeMap<String, Server>, Error> {
    let value = parse_table(body).map_err(|_| Error::InvalidDirectory)?;
    let rows = value
        .get("data")
        .and_then(|v| v.get("server_list"))
        .and_then(Value::table)
        .filter(|rows| !rows.is_empty())
        .ok_or(Error::InvalidDirectory)?;
    let mut output = BTreeMap::new();
    for row in rows.values() {
        let id = row
            .get("srv_id")
            .and_then(Value::text)
            .filter(|id| valid_server_id(id))
            .ok_or(Error::InvalidDirectory)?;
        let host = row
            .get("ip")
            .and_then(Value::text)
            .ok_or(Error::InvalidDirectory)?
            .parse::<IpAddr>()
            .map_err(|_| Error::InvalidDirectory)?;
        let port = row
            .get("erl_port")
            .and_then(Value::integer)
            .and_then(|n| u16::try_from(n).ok())
            .filter(|p| *p > 0)
            .ok_or(Error::InvalidDirectory)?;
        let name = row
            .get("srv_name")
            .and_then(Value::text)
            .filter(|s| !s.trim().is_empty() && s.len() <= 512)
            .ok_or(Error::InvalidDirectory)?;
        let server = Server {
            id: id.into(),
            host,
            port,
            name: name.into(),
        };
        if output.insert(id.into(), server).is_some() {
            return Err(Error::InvalidDirectory);
        }
    }
    Ok(output)
}

pub fn role_server_hints(body: &str) -> Result<Vec<String>, Error> {
    let value = parse_table(body).map_err(|_| Error::InvalidDirectory)?;
    if value.get("msg").and_then(Value::text) != Some("info") {
        return Err(Error::InvalidDirectory);
    }
    let rows = value
        .get("data")
        .and_then(|v| v.get("role_list"))
        .and_then(Value::table)
        .ok_or(Error::InvalidDirectory)?;
    let mut output = Vec::new();
    let mut seen = HashSet::new();
    for row in rows.values() {
        let id = row
            .get("srv_id")
            .and_then(Value::text)
            .filter(|id| valid_server_id(id))
            .ok_or(Error::InvalidDirectory)?;
        if seen.insert(id) {
            output.push(id.into());
        }
    }
    Ok(output)
}

fn cdn_salt(body: &str) -> Result<Zeroizing<String>, Error> {
    let value = parse_table(body).map_err(|_| Error::InvalidDirectory)?;
    value
        .get("cdn3")
        .and_then(Value::text)
        .filter(|s| super::valid_secret(s) && s.len() <= 256)
        .map(|s| Zeroizing::new(s.into()))
        .ok_or(Error::InvalidDirectory)
}

fn confirm_identity(
    body: &str,
    credentials: &Credentials,
    channel: Channel,
) -> Result<IdentityMode, Error> {
    let value = parse_table(body).map_err(|_| Error::IdentityMismatch)?;
    if value.get("error").and_then(Value::text) != Some("success") {
        return Err(Error::IdentityMismatch);
    }
    let data = value.get("data").ok_or(Error::IdentityMismatch)?;
    let code = data
        .get("code")
        .and_then(Value::integer)
        .ok_or(Error::IdentityMismatch)?;
    let identity = data
        .get("data")
        .and_then(|v| v.get("openId"))
        .ok_or(Error::IdentityMismatch)?;
    if code == 0 && identity.identity().as_deref() == Some(credentials.uid.as_str()) {
        return Ok(IdentityMode::MappedIdentity);
    }
    if channel == Channel::H365
        && code == 1
        && identity.text() == Some("")
        && credentials.h365_confirmed
        && super::valid_secret(&credentials.token)
    {
        return Ok(IdentityMode::H365DirectToken);
    }
    Err(Error::IdentityMismatch)
}

impl AuthClient {
    pub async fn prepare_directory(
        &self,
        credentials: &Credentials,
        channel: Channel,
        target: Option<&str>,
        cancel: &CancellationToken,
    ) -> Result<Directory, Error> {
        let origins: Vec<_> = std::iter::once(channel.web())
            .chain(WEB_HOSTS.iter().copied())
            .collect();
        self.prepare_at(credentials, channel, target, &origins, cancel)
            .await
    }

    async fn prepare_at(
        &self,
        credentials: &Credentials,
        channel: Channel,
        target: Option<&str>,
        origins: &[&str],
        cancel: &CancellationToken,
    ) -> Result<Directory, Error> {
        if channel == Channel::Xigu && !credentials.xigu_confirmed {
            return Err(Error::InvalidCredentials);
        }
        if target.is_some_and(|id| !valid_server_id(id)) {
            return Err(Error::InvalidInput);
        }
        let mut tried = HashSet::new();
        for &origin in origins {
            if !tried.insert(origin) {
                continue;
            }
            let (_, body) = match self
                .public_read(
                    origin,
                    "/api.php/local/local/cdn/",
                    &[("channel", channel.id())],
                    false,
                    cancel,
                )
                .await
            {
                Ok(response) => response,
                Err(error @ (Error::Cancelled | Error::AccountSource(_) | Error::AdmittedSource(_))) => return Err(error),
                Err(_) => continue,
            };
            let salt = match cdn_salt(&body) {
                Ok(salt) => salt,
                Err(_) => continue,
            };
            let query = [
                ("account", credentials.uid.as_str()),
                ("platform", "demo"),
                ("chanleId", channel.id()),
                ("srvid", target.unwrap_or("")),
            ];
            let (_, body) = match self
                .public_read(origin, "/api/role.php", &query, true, cancel)
                .await
            {
                Ok(response) => response,
                Err(error @ (Error::Cancelled | Error::AccountSource(_) | Error::AdmittedSource(_))) => return Err(error),
                Err(_) => continue,
            };
            let servers = match server_directory(&body) {
                Ok(servers) => servers,
                Err(_) => continue,
            };
            if target.is_some_and(|id| !servers.contains_key(id)) {
                continue;
            }
            if channel == Channel::Xigu {
                return Ok(Directory {
                    servers, origin: origin.into(), salt,
                    identity_mode: IdentityMode::XiguSdkToken,
                });
            }
            // Token exchange is never retried on another origin, including a lost response.
            let request = self
                .http
                .post(format!("{origin}/api.php/pf/sdk/base_info"))
                .query(&[("code", credentials.code.as_str())])
                .body("");
            let (status, body) = self.request(request, cancel).await?;
            if status != 200 {
                return Err(Error::Http(status));
            }
            let identity_mode = confirm_identity(&body, credentials, channel)?;
            return Ok(Directory {
                servers,
                origin: origin.into(),
                salt,
                identity_mode,
            });
        }
        Err(Error::InvalidDirectory)
    }

    async fn public_read(
        &self,
        origin: &str,
        path: &str,
        query: &[(&str, &str)],
        post: bool,
        cancel: &CancellationToken,
    ) -> Result<(u16, Zeroizing<String>), Error> {
        for attempt in 0..2 {
            let request = if post {
                self.http.post(format!("{origin}{path}")).body("")
            } else {
                self.http.get(format!("{origin}{path}"))
            };
            let request = request
                .query(query)
                .header("User-Agent", "Dalvik/2.1.0 (Linux; U; Android 12)")
                .header("Content-Type", "application/x-www-form-urlencoded")
                .timeout(Duration::from_secs(if attempt == 0 { 12 } else { 6 }));
            match self.request(request, cancel).await {
                Err(Error::Network | Error::Timeout) if attempt == 0 => continue,
                Ok((200, body)) => return Ok((200, body)),
                Ok((status, _)) => return Err(Error::Http(status)),
                Err(error) => return Err(error),
            }
        }
        Err(Error::Network)
    }

    pub async fn fetch_role_hints(
        &self,
        directory: &Directory,
        credentials: &Credentials,
        channel: Channel,
        cancel: &CancellationToken,
    ) -> Result<Vec<String>, Error> {
        let request = self
            .http
            .post(format!("{}/api/role_list.php", directory.origin))
            .query(&[
                ("account", credentials.uid.as_str()),
                ("app_route", channel.id()),
            ])
            .body("");
        let (status, body) = self.request(request, cancel).await?;
        if status != 200 {
            return Err(Error::Http(status));
        }
        role_server_hints(&body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn xigu_directory_keeps_sdk_identity_without_plus18_exchange() {
        use tokio::{io::{AsyncReadExt, AsyncWriteExt}, net::TcpListener};
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            let mut paths = Vec::new();
            for body in ["{cdn3='fixture-salt'}", "{data={server_list={[1]={srv_id='ns_300',ip='192.0.2.1',erl_port=9472,srv_name='Fixture'}}}}"] {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut request = Vec::new();
                while !request.windows(4).any(|part| part == b"\r\n\r\n") {
                    let mut buffer = [0; 2048];
                    let count = stream.read(&mut buffer).await.unwrap();
                    assert_ne!(count, 0);
                    request.extend_from_slice(&buffer[..count]);
                    assert!(request.len() < 16 * 1024);
                }
                paths.push(String::from_utf8(request).unwrap().lines().next().unwrap().to_owned());
                stream.write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).await.unwrap();
            }
            paths
        });
        let client = AuthClient::new().unwrap();
        let mut credentials = Credentials::new("xigu_123".into(), "xigu_123".into(), "fixture-sdk-ticket".into(), false).unwrap();
        let cancel = CancellationToken::new();
        assert!(matches!(client.prepare_at(&credentials, Channel::Xigu, None, &[&origin], &cancel).await, Err(Error::InvalidCredentials)));
        credentials.xigu_confirmed = true;
        let directory = client.prepare_at(&credentials, Channel::Xigu, Some("ns_300"), &[&origin], &cancel).await.unwrap();
        assert_eq!(directory.identity_mode, IdentityMode::XiguSdkToken);
        let paths = server.await.unwrap();
        assert_eq!(paths.len(), 2);
        assert!(paths[1].contains("account=xigu_123"));
        assert!(paths[1].contains("chanleId=xigu"));
        assert!(paths.iter().all(|path| !path.contains("base_info")));
    }

    fn credentials(h365: bool) -> Credentials {
        Credentials::new(
            "42".into(),
            "fixture-code".into(),
            "fixture-token".into(),
            h365,
        )
        .unwrap()
    }

    #[test]
    fn parses_directory_and_rejects_invalid_or_duplicate_rows() {
        let row = "{srv_id='ns_300',ip='192.0.2.1',erl_port=9472,srv_name='测试'}";
        let body = format!("{{data={{server_list={{[1]={row}}}}}}}");
        let servers = server_directory(&body).unwrap();
        assert_eq!(servers["ns_300"].port, 9472);
        for broken in [
            body.replace("9472", "65536"),
            body.replace("9472", "true"),
            body.replace("192.0.2.1", "example.com"),
            body.replace("ns_300", "ns_0300"),
            format!("{{data={{server_list={{[1]={row},[2]={row}}}}}}}"),
        ] {
            assert!(server_directory(&broken).is_err());
        }
    }

    #[test]
    fn identity_exception_is_narrow_and_typed() {
        let normal = "{error='success',data={code=0,data={openId=42}}}";
        assert_eq!(
            confirm_identity(normal, &credentials(false), Channel::Gjx).unwrap(),
            IdentityMode::MappedIdentity
        );
        for broken in [
            normal.replace("42", "43"),
            normal.replace("code=0", "code='0'"),
            normal.replace("success", "failure"),
            normal.replace("42", "true"),
        ] {
            assert!(confirm_identity(&broken, &credentials(true), Channel::H365).is_err());
        }
        let direct = "{error='success',data={code=1,data={openId=''}}}";
        assert!(confirm_identity(direct, &credentials(true), Channel::Gjx).is_err());
        assert!(confirm_identity(direct, &credentials(false), Channel::H365).is_err());
        assert_eq!(
            confirm_identity(direct, &credentials(true), Channel::H365).unwrap(),
            IdentityMode::H365DirectToken
        );
    }

    #[test]
    fn hints_are_not_limited_to_three_or_six() {
        let rows = (1..=31)
            .map(|n| format!("[{n}]={{srv_id='ns_{n}'}}"))
            .collect::<Vec<_>>()
            .join(",");
        assert_eq!(
            role_server_hints(&format!("{{msg='info',data={{role_list={{{rows}}}}}}}"))
                .unwrap()
                .len(),
            31
        );
        assert!(role_server_hints("{msg='info',data={role_list={}}}")
            .unwrap()
            .is_empty());
        assert!(role_server_hints("{msg='info',data={role_list={false}}}").is_err());
        assert!(cdn_salt("{cdn3='salt'} trailing").is_err());
    }

    #[tokio::test]
    async fn real_http_identity_rejection_never_falls_back_to_another_origin() {
        use tokio::{
            io::{AsyncReadExt, AsyncWriteExt},
            net::TcpListener,
        };
        let first = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let second = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let origin = format!("http://{}", first.local_addr().unwrap());
        let other = format!("http://{}", second.local_addr().unwrap());
        let server = tokio::spawn(async move {
            let responses = ["{cdn3='fixture-salt'}", "{data={server_list={[1]={srv_id='ns_300',ip='192.0.2.1',erl_port=9472,srv_name='fixture'}}}}", "{error='success',data={code=0,data={openId='different'}}}"];
            let mut paths = Vec::new();
            for body in responses {
                let (mut stream, _) = first.accept().await.unwrap();
                let mut header = Vec::new();
                loop {
                    let byte = stream.read_u8().await.unwrap();
                    header.push(byte);
                    if header.ends_with(b"\r\n\r\n") {
                        break;
                    }
                    assert!(header.len() < 8192);
                }
                paths.push(
                    String::from_utf8(header)
                        .unwrap()
                        .lines()
                        .next()
                        .unwrap()
                        .to_owned(),
                );
                stream.write_all(format!("HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",body.len()).as_bytes()).await.unwrap();
            }
            paths
        });
        let client = AuthClient::new().unwrap();
        let result = client
            .prepare_at(
                &credentials(false),
                Channel::Gjx,
                Some("ns_300"),
                &[&origin, &other],
                &CancellationToken::new(),
            )
            .await;
        assert!(matches!(result, Err(Error::IdentityMismatch)));
        let paths = server.await.unwrap();
        assert_eq!(paths.len(), 3);
        assert!(paths[0].starts_with("GET /api.php/local/local/cdn/"));
        assert!(paths[1].starts_with("POST /api/role.php?"));
        assert!(paths[2].starts_with("POST /api.php/pf/sdk/base_info?"));
        assert!(
            tokio::time::timeout(Duration::from_millis(80), second.accept())
                .await
                .is_err()
        );
    }
}
