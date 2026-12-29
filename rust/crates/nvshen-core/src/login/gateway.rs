use super::{
    auth::AdmittedSourceGuard,
    directory::{valid_server_id, Directory, Server},
    fingerprint, md5, Channel, Credentials, Error,
};
use crate::{
    codec::Codec,
    transport::{Effect, RequestSpec, Session},
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, HashSet},
    net::SocketAddr,
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

const LOGSIGN_SALT: &str = "DEMO_LOGSIGN_SALT";

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Role {
    pub rid: u32,
    #[serde(rename(deserialize = "srv_id", serialize = "serverId"))]
    pub server_id: String,
    pub name: String,
    #[serde(rename(deserialize = "lev", serialize = "level"))]
    pub level: u16,
}

impl Role {
    fn validate(&self) -> bool {
        self.rid > 0
            && valid_server_id(&self.server_id)
            && !self.name.trim().is_empty()
            && self.name.len() <= 512
    }
    fn same_identity(&self, other: &Self) -> bool {
        self.rid == other.rid && self.server_id == other.server_id && self.name == other.name
    }
}

pub struct Discovery {
    pub roles: Vec<Role>,
    pub failed_servers: Vec<String>,
    pub complete: bool,
    // The origin gateway is not necessarily the role's own server after a merge.
    gateways: BTreeMap<(u32, String), String>,
    pub(super) last_failure: Option<Error>,
}

impl Discovery {
    #[cfg(all(test, windows))]
    pub(crate) fn scripted_role(role: Role) -> Self {
        Self {
            gateways: BTreeMap::from([(
                (role.rid, role.server_id.clone()),
                role.server_id.clone(),
            )]),
            roles: vec![role],
            failed_servers: vec![],
            complete: true,
            last_failure: None,
        }
    }

    pub fn contains(&self, role: &Role) -> bool {
        self.roles.iter().any(|r| r.same_identity(role))
    }

    pub(super) fn retain_original(&mut self, role: &Role) {
        self.roles.retain(|row| row.same_identity(role));
        self.gateways.retain(|(rid, server), _| {
            !self.roles.is_empty() && *rid == role.rid && *server == role.server_id
        });
    }
}

pub async fn discover(
    credentials: &Credentials,
    account: &str,
    channel: Channel,
    directory: &Directory,
    hints: &[String],
    target: Option<&str>,
    cancel: &CancellationToken,
) -> Result<Discovery, Error> {
    discover_for_account(
        credentials, account, channel, directory, hints, target, cancel, None,
    )
    .await
}

pub(crate) async fn discover_for_account(
    credentials: &Credentials,
    account: &str,
    channel: Channel,
    directory: &Directory,
    hints: &[String],
    target: Option<&str>,
    cancel: &CancellationToken,
    account_guard: Option<&crate::accounts::AccountGuard>,
) -> Result<Discovery, Error> {
    discover_admitted(
        credentials, account, channel, directory, hints, target, cancel, account_guard, None,
    )
    .await
}

pub(in crate::login) async fn discover_admitted(
    credentials: &Credentials,
    account: &str,
    channel: Channel,
    directory: &Directory,
    hints: &[String],
    target: Option<&str>,
    cancel: &CancellationToken,
    account_guard: Option<&crate::accounts::AccountGuard>,
    source_guard: Option<&AdmittedSourceGuard>,
) -> Result<Discovery, Error> {
    check_login_sources(account_guard, source_guard)?;
    if cancel.is_cancelled() {
        return Err(Error::Cancelled);
    }
    let mut candidates = Vec::new();
    let mut seen = HashSet::new();
    for id in target.into_iter().chain(hints.iter().map(String::as_str)) {
        if directory.servers.contains_key(id) && seen.insert(id.to_owned()) {
            candidates.push(id.to_owned());
        }
    }
    if candidates.is_empty() {
        return Err(Error::MissingServer);
    }
    let mut roles = BTreeMap::new();
    let mut gateways = BTreeMap::new();
    let mut failed_servers = Vec::new();
    let mut last_failure = None;
    for id in candidates {
        check_login_sources(account_guard, source_guard)?;
        if cancel.is_cancelled() {
            return Err(Error::Cancelled);
        }
        match query_gateway(
            credentials,
            account,
            channel,
            directory,
            &id,
            cancel,
            account_guard,
            source_guard,
        )
        .await
        {
            Ok((session, found)) => {
                session.close().await;
                check_login_sources(account_guard, source_guard)?;
                for role in found {
                    let key = (role.rid, role.server_id.clone());
                    if roles
                        .get(&key)
                        .is_some_and(|old: &Role| !old.same_identity(&role))
                    {
                        return Err(Error::RoleMismatch);
                    }
                    gateways.insert(key.clone(), id.clone());
                    roles.insert(key, role);
                }
                if target.is_some() && !roles.is_empty() {
                    break;
                }
            }
            Err(Error::Cancelled) => return Err(Error::Cancelled),
            Err(error @ Error::AccountSource(_)) => return Err(error),
            Err(error @ Error::AdmittedSource(_)) => return Err(error),
            Err(error) => {
                #[cfg(all(debug_assertions,target_os="android"))]
                eprintln!("[gateway-discovery-refusal] server={id} reason={error}");
                failed_servers.push(id);
                last_failure = Some(error);
            },
        }
    }
    // Hints missing from the directory are unresolved, not an empty successful shard.
    for id in hints {
        if !directory.servers.contains_key(id) && !failed_servers.contains(id) {
            failed_servers.push(id.clone());
        }
    }
    check_login_sources(account_guard, source_guard)?;
    Ok(Discovery {
        roles: roles.into_values().collect(),
        complete: failed_servers.is_empty(),
        failed_servers,
        gateways,
        last_failure,
    })
}

pub async fn connect_role(
    credentials: &Credentials,
    account: &str,
    channel: Channel,
    directory: &Directory,
    discovery: &Discovery,
    role: &Role,
    cancel: &CancellationToken,
) -> Result<(Session, Value), Error> {
    connect_role_for_account(
        credentials, account, channel, directory, discovery, role, cancel, None,
    )
    .await
}

pub(crate) async fn connect_role_for_account(
    credentials: &Credentials,
    account: &str,
    channel: Channel,
    directory: &Directory,
    discovery: &Discovery,
    role: &Role,
    cancel: &CancellationToken,
    account_guard: Option<&crate::accounts::AccountGuard>,
) -> Result<(Session, Value), Error> {
    connect_role_admitted(
        credentials, account, channel, directory, discovery, role, cancel, account_guard, None,
    )
    .await
}

pub(in crate::login) async fn connect_role_admitted(
    credentials: &Credentials,
    account: &str,
    channel: Channel,
    directory: &Directory,
    discovery: &Discovery,
    role: &Role,
    cancel: &CancellationToken,
    account_guard: Option<&crate::accounts::AccountGuard>,
    source_guard: Option<&AdmittedSourceGuard>,
) -> Result<(Session, Value), Error> {
    check_login_sources(account_guard, source_guard)?;
    if let Some(guard) = account_guard {
        guard
            .require_original(account, channel.id(), role)
            .map_err(Error::AccountSource)?;
    }
    if !role.validate() || !discovery.contains(role) {
        return Err(Error::RoleMismatch);
    }
    let origin = discovery
        .gateways
        .get(&(role.rid, role.server_id.clone()))
        .ok_or(Error::RoleMismatch)?;
    let (session, verified) = query_gateway(
        credentials,
        account,
        channel,
        directory,
        origin,
        cancel,
        account_guard,
        source_guard,
    )
    .await?;
    if !verified.iter().any(|r| r.same_identity(role)) {
        if source_guard.is_some() {
            session.close().await;
        } else {
            session.disconnect();
        }
        return Err(Error::RoleMismatch);
    }
    match enter_role_admitted(&session, role, cancel, account_guard, source_guard).await {
        Ok(assets) => Ok((session, assets)),
        Err(error) => {
            if source_guard.is_some() {
                session.close().await;
            } else {
                session.disconnect();
            }
            Err(error)
        }
    }
}

async fn query_gateway(
    credentials: &Credentials,
    account: &str,
    channel: Channel,
    directory: &Directory,
    server_id: &str,
    cancel: &CancellationToken,
    account_guard: Option<&crate::accounts::AccountGuard>,
    source_guard: Option<&AdmittedSourceGuard>,
) -> Result<(Session, Vec<Role>), Error> {
    check_login_sources(account_guard, source_guard)?;
    let server = directory
        .servers
        .get(server_id)
        .ok_or(Error::MissingServer)?;
    let codec = Arc::new(Codec::new(crate::PROTOCOL).map_err(|_| Error::InvalidResponse)?);
    let session = Session::connect(SocketAddr::new(server.host, server.port), codec, cancel)
        .await
        .map_err(map_transport)?;
    let result = async {
        check_login_sources(account_guard, source_guard)?;
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| Error::InvalidInput)?
            .as_secs();
        let body = gateway_body(
            credentials,
            account,
            channel,
            server,
            &directory.salt,
            timestamp,
        )?;
        check_login_sources(account_guard, source_guard)?;
        let reply = request_account_stage(
            &session,
            RequestSpec {
                command: 1110,
                expected: 1110,
                effect: Effect::ReadOnly,
                timeout: Duration::from_secs(8),
            },
            body.to_vec(),
            None,
            cancel,
            account_guard,
            source_guard,
        )
        .await?;
        let value = reply.data.ok_or(Error::InvalidResponse)?;
        if value.get("code").and_then(Value::as_u64) != Some(1) {
            return Err(Error::GatewayRejected);
        }
        let roles: Vec<Role> =
            serde_json::from_value(value.get("roles").ok_or(Error::InvalidResponse)?.clone())
                .map_err(|_| Error::InvalidResponse)?;
        if roles.iter().any(|r| !r.validate()) {
            return Err(Error::InvalidResponse);
        }
        let mut seen = HashSet::new();
        if roles
            .iter()
            .any(|r| !seen.insert((r.rid, r.server_id.as_str())))
        {
            return Err(Error::InvalidResponse);
        }
        check_login_sources(account_guard, source_guard)?;
        Ok(roles)
    }
    .await;
    match result {
        Ok(roles) => Ok((session, roles)),
        Err(error) => {
            if source_guard.is_some() {
                session.close().await;
            } else {
                session.disconnect();
            }
            Err(error)
        }
    }
}

pub fn gateway_body(
    credentials: &Credentials,
    account: &str,
    channel: Channel,
    server: &Server,
    salt: &str,
    timestamp: u64,
) -> Result<Zeroizing<Vec<u8>>, Error> {
    if !valid_server_id(&server.id) || !super::valid_secret(salt) || salt.len() > 256 {
        return Err(Error::InvalidInput);
    }
    let fp = fingerprint(account);
    let timestamp = timestamp.to_string();
    let logsign = md5(format!(
        "sszg{}{}{}{}false{LOGSIGN_SALT}",
        credentials.uid.as_str(),
        fp.device_id,
        fp.idfa,
        channel.id()
    ));
    let password = Zeroizing::new(md5(format!(
        "{}{timestamp}{salt}",
        credentials.uid.as_str()
    )));
    let package = format!("com.game.nns.{}", channel.id());
    let pairs = [
        ("account", credentials.uid.as_str()),
        ("timestamp", timestamp.as_str()),
        ("enter_srv_id", server.id.as_str()),
        ("platform", "demo"),
        ("device_id", fp.device_id.as_str()),
        ("device_type", "android"),
        ("gettui_cid", ""),
        ("idfa", fp.idfa.as_str()),
        ("token", credentials.code.as_str()),
        ("channel", channel.id()),
        ("sign", ""),
        ("ip", ""),
        ("logsign", logsign.as_str()),
        ("os_ver", "android_12"),
        ("carrier_name", "无卡"),
        ("net_type", "wifi"),
        ("os", "android"),
        ("emulator", "false"),
        ("app_name", channel.app_name()),
        ("package_name", package.as_str()),
        ("package_version", "1.2.0"),
        ("now_ver", "v155"),
        ("srv_lock_ver", "v200401"),
        ("accflag", "1"),
        ("icebird_resp", ""),
        ("icebird_body", ""),
        ("password", password.as_str()),
    ];
    let mut output = Zeroizing::new(Vec::new());
    output.extend((pairs.len() as u16).to_be_bytes());
    for (key, value) in pairs {
        for text in [key, value] {
            let size = u16::try_from(text.len()).map_err(|_| Error::InvalidCredentials)?;
            output.extend(size.to_be_bytes());
            output.extend(text.as_bytes());
        }
    }
    Ok(output)
}

async fn enter_role(
    session: &Session,
    role: &Role,
    cancel: &CancellationToken,
) -> Result<Value, Error> {
    enter_role_for_account(session, role, cancel, None).await
}

async fn enter_role_for_account(
    session: &Session,
    role: &Role,
    cancel: &CancellationToken,
    account_guard: Option<&crate::accounts::AccountGuard>,
) -> Result<Value, Error> {
    enter_role_admitted(session, role, cancel, account_guard, None).await
}

async fn enter_role_admitted(
    session: &Session,
    role: &Role,
    cancel: &CancellationToken,
    account_guard: Option<&crate::accounts::AccountGuard>,
    source_guard: Option<&AdmittedSourceGuard>,
) -> Result<Value, Error> {
    check_login_sources(account_guard, source_guard)?;
    let codec = Codec::new(crate::PROTOCOL).map_err(|_| Error::InvalidResponse)?;
    let body = codec
        .encode(10102, &json!({"rid":role.rid,"srv_id":role.server_id}))
        .map_err(|_| Error::InvalidResponse)?;
    let ack = request_account_stage(
        session,
        RequestSpec {
            command: 10102,
            expected: 10102,
            effect: Effect::Mutation,
            timeout: Duration::from_secs(12),
        },
        body,
        None,
        cancel,
        account_guard,
        source_guard,
    )
    .await?;
    if ack
        .data
        .as_ref()
        .and_then(|v| v.get("code"))
        .and_then(Value::as_u64)
        != Some(1)
    {
        return Err(Error::GatewayRejected);
    }
    // Initialization is always sent, even when a post-ACK asset frame is already buffered.
    let init = codec
        .encode(10300, &json!({}))
        .map_err(|_| Error::InvalidResponse)?;
    check_login_sources(account_guard, source_guard)?;
    let assets = request_account_stage(
        session,
        RequestSpec {
            command: 10300,
            expected: 10302,
            effect: Effect::ReadOnly,
            timeout: Duration::from_secs(8),
        },
        init,
        Some(ack.sequence),
        cancel,
        account_guard,
        source_guard,
    )
    .await?;
    let value = assets.data.ok_or(Error::MissingAssets)?;
    if assets.sequence <= ack.sequence || !valid_assets(&value) {
        return Err(Error::MissingAssets);
    }
    Ok(value)
}

fn check_login_sources(
    account_guard: Option<&crate::accounts::AccountGuard>,
    source_guard: Option<&AdmittedSourceGuard>,
) -> Result<(), Error> {
    account_guard.map_or(Ok(()), |guard| {
        guard.recheck().map_err(Error::AccountSource)
    })?;
    source_guard.map_or(Ok(()), |guard| guard.recheck().map_err(Error::AdmittedSource))
}

async fn request_account_stage(
    session: &Session,
    spec: RequestSpec,
    body: Vec<u8>,
    after_sequence: Option<u64>,
    cancel: &CancellationToken,
    account_guard: Option<&crate::accounts::AccountGuard>,
    source_guard: Option<&AdmittedSourceGuard>,
) -> Result<crate::transport::Packet, Error> {
    check_login_sources(account_guard, source_guard)?;
    let result = session
        .request_admitted_account_stage(
            spec, body, after_sequence, cancel, account_guard, source_guard,
        )
        .await;
    check_login_sources(account_guard, source_guard)?;
    result.map_err(map_transport)
}

/// Validate the complete role-base observation with the existing Role rules.
/// This predicate grants no selection, journal, or send authority.
pub(crate) fn valid_role_base(value:&Value)->bool {
    serde_json::from_value::<Role>(value.clone()).is_ok_and(|role|role.validate())
}

pub fn valid_assets(value: &Value) -> bool {
    let Some(object) = value.as_object() else {
        return false;
    };
    ["lev", "coin", "activity"]
        .iter()
        .all(|key| object.contains_key(*key))
        && object.iter().all(|(key, value)| {
            !key.starts_with('_')
                && value.as_u64().is_some_and(|n| {
                    n <= if ["lev", "activity", "fj_activity"].contains(&key.as_str()) {
                        u16::MAX as u64
                    } else {
                        u32::MAX as u64
                    }
                })
        })
}

fn map_transport(error: crate::transport::Error) -> Error {
    use crate::transport::Cause;
    match error.cause {
        Cause::Cancelled => Error::Cancelled,
        Cause::Timeout => Error::Timeout,
        Cause::Disconnected => Error::Disconnected,
        Cause::InvalidPacket | Cause::ScopeChanged => Error::InvalidResponse,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codec::{encode_fields, frame};
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::{TcpListener, TcpStream},
    };

    async fn wire(stream: &mut TcpStream) -> u16 {
        let size = stream.read_u32().await.unwrap();
        let cmd = stream.read_u16().await.unwrap();
        let mut data = vec![0; size as usize - 2];
        stream.read_exact(&mut data).await.unwrap();
        cmd
    }
    fn reply(command: u16, values: Value) -> Vec<u8> {
        let codec = Codec::new(crate::PROTOCOL).unwrap();
        frame(
            command,
            &encode_fields(&codec.schema.recv[&command.to_string()], &values, 0).unwrap(),
        )
        .unwrap()
    }

    #[tokio::test]
    async fn initialization_is_sent_and_pre_ack_assets_ignored() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut preamble = vec![0; crate::transport::PREAMBLE.len()];
            stream.read_exact(&mut preamble).await.unwrap();
            assert_eq!(wire(&mut stream).await, 1197);
            assert_eq!(wire(&mut stream).await, 10102);
            let mut bytes = reply(10302, json!({"lev":1,"coin":111,"activity":1}));
            bytes.extend(reply(10102, json!({"code":1,"timestamp":1793620000})));
            bytes.extend(reply(10302, json!({"lev":2,"coin":222,"activity":2})));
            stream.write_all(&bytes).await.unwrap();
            assert_eq!(wire(&mut stream).await, 10300);
            let _ = stream.read_u8().await;
        });
        let cancel = CancellationToken::new();
        let session = Session::connect(
            addr,
            Arc::new(Codec::new(crate::PROTOCOL).unwrap()),
            &cancel,
        )
        .await
        .unwrap();
        let role = Role {
            rid: 1,
            server_id: "ns_300".into(),
            name: "fixture".into(),
            level: 1,
        };
        let assets = enter_role(&session, &role, &cancel).await.unwrap();
        assert_eq!(assets["coin"], 222);
        session.disconnect();
        server.await.unwrap();
    }

    #[test]
    fn role_identity_includes_server_and_name_but_not_level() {
        let role = Role {
            rid: 7,
            server_id: "ns_300".into(),
            name: "fixture".into(),
            level: 1,
        };
        assert!(!role.same_identity(&Role {
            server_id: "ns_471".into(),
            ..role.clone()
        }));
        assert!(!role.same_identity(&Role {
            name: "other".into(),
            ..role.clone()
        }));
        assert!(role.same_identity(&Role {
            level: 100,
            ..role.clone()
        }));
    }

    #[test]
    fn asset_values_do_not_accept_bool_negative_or_diagnostics() {
        assert!(valid_assets(&json!({"lev":1,"coin":1,"activity":1})));
        for value in [
            json!({"lev":true,"coin":1,"activity":1}),
            json!({"lev":1,"coin":-1,"activity":1}),
            json!({"lev":1,"coin":1,"activity":65536}),
            json!({"lev":1,"coin":1,"activity":1,"_dec_err":0}),
        ] {
            assert!(!valid_assets(&value));
        }
    }

    #[tokio::test]
    async fn all_31_shards_are_verified_and_selected_gateway_is_reopened() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let mut visited = Vec::new();
            for attempt in 0..32 {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut preamble = vec![0; crate::transport::PREAMBLE.len()];
                stream.read_exact(&mut preamble).await.unwrap();
                assert_eq!(preamble, crate::transport::PREAMBLE);
                assert_eq!(wire(&mut stream).await, 1197);
                let size = stream.read_u32().await.unwrap();
                assert_eq!(stream.read_u16().await.unwrap(), 1110);
                let mut body = vec![0; size as usize - 2];
                stream.read_exact(&mut body).await.unwrap();
                let mut cursor = std::io::Cursor::new(body.as_slice());
                let count = std::io::Read::read_exact;
                let mut length = [0; 2];
                count(&mut cursor, &mut length).unwrap();
                let mut pairs = BTreeMap::new();
                for _ in 0..u16::from_be_bytes(length) {
                    let mut read_text = || {
                        count(&mut cursor, &mut length).unwrap();
                        let mut text = vec![0; u16::from_be_bytes(length) as usize];
                        count(&mut cursor, &mut text).unwrap();
                        String::from_utf8(text).unwrap()
                    };
                    let key = read_text();
                    let value = read_text();
                    pairs.insert(key, value);
                }
                let id = pairs["enter_srv_id"].clone();
                visited.push(id.clone());
                let name = if attempt == 31 {
                    "changed-name"
                } else {
                    "fixture"
                };
                stream
                    .write_all(&reply(
                        1110,
                        json!({"code":1,"roles":[{"rid":7,"srv_id":id,"name":name,"lev":1}]}),
                    ))
                    .await
                    .unwrap();
                // Discovery closes each connection, and changed names must not enter another role.
                assert!(stream.read_u8().await.is_err());
            }
            visited
        });
        let hints: Vec<String> = (1..=31).map(|n| format!("ns_{n}")).collect();
        let directory = Directory {
            servers: hints
                .iter()
                .map(|id| {
                    (
                        id.clone(),
                        Server {
                            id: id.clone(),
                            host: address.ip(),
                            port: address.port(),
                            name: "fixture".into(),
                        },
                    )
                })
                .collect(),
            origin: "http://fixture.invalid".into(),
            salt: Zeroizing::new("fixture-salt".into()),
            identity_mode: super::super::directory::IdentityMode::MappedIdentity,
        };
        let credentials = Credentials::new(
            "42".into(),
            "fixture-code".into(),
            "fixture-token".into(),
            false,
        )
        .unwrap();
        let cancel = CancellationToken::new();
        let discovery = discover(
            &credentials,
            "fixture-account",
            Channel::Gjx,
            &directory,
            &hints,
            None,
            &cancel,
        )
        .await
        .unwrap();
        assert_eq!(discovery.roles.len(), 31);
        assert!(discovery.complete);
        let selected = discovery
            .roles
            .iter()
            .find(|r| r.server_id == "ns_3")
            .unwrap();
        assert!(matches!(
            connect_role(
                &credentials,
                "fixture-account",
                Channel::Gjx,
                &directory,
                &discovery,
                selected,
                &cancel
            )
            .await,
            Err(Error::RoleMismatch)
        ));
        let visited = server.await.unwrap();
        assert_eq!(&visited[..31], &hints);
        assert_eq!(visited[31], "ns_3");
    }

    #[tokio::test]
    async fn cancelled_discovery_stops_before_missing_directory() {
        let directory = Directory {
            servers: BTreeMap::new(),
            origin: "http://fixture.invalid".into(),
            salt: Zeroizing::new("fixture-salt".into()),
            identity_mode: super::super::directory::IdentityMode::MappedIdentity,
        };
        let credentials = Credentials::new(
            "42".into(),
            "fixture-code".into(),
            "fixture-token".into(),
            false,
        )
        .unwrap();
        let cancel = CancellationToken::new();
        cancel.cancel();
        assert!(matches!(
            discover(
                &credentials,
                "fixture",
                Channel::Gjx,
                &directory,
                &["ns_300".into()],
                None,
                &cancel
            )
            .await,
            Err(Error::Cancelled)
        ));
    }
}
