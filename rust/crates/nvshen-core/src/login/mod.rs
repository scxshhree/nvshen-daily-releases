pub mod auth;
pub mod directory;
pub mod gateway;
pub mod lease;
pub mod legacy_process;
pub mod recovery;
pub mod service;
pub mod xigu;

use serde::{Deserialize, Serialize};
use thiserror::Error;
use zeroize::Zeroizing;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Channel {
    Gjx,
    H365,
    Lsj,
    Jgg,
    Gk,
    Erolabs,
    Jsgame,
    G18,
    Xigu,
}

impl Channel {
    pub fn id(self) -> &'static str {
        match self {
            Self::Gjx => "gjx",
            Self::H365 => "h365",
            Self::Lsj => "lsj",
            Self::Jgg => "jgg",
            Self::Gk => "gk",
            Self::Erolabs => "erolabs",
            Self::Jsgame => "jsgame",
            Self::G18 => "g18",
            Self::Xigu => "xigu",
        }
    }

    pub fn app_name(self) -> &'static str {
        if self == Self::H365 {
            "絕區女神"
        } else {
            "女神轉生"
        }
    }

    pub fn web(self) -> &'static str {
        if self == Self::Jgg {
            "http://api.ruianbazhen.mobi"
        } else {
            "http://api.ybwk.xyz"
        }
    }
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum Error {
    #[error("社区源码版未配置渠道 SDK，无法登录")]
    CommunityBuild,
    #[error("已取消登录")]
    Cancelled,
    #[error("登录请求超时")]
    Timeout,
    #[error("登录服务连接失败")]
    Network,
    #[error("登录服务证书验证失败")]
    Certificate,
    #[error("登录服务返回 HTTP {0}")]
    Http(u16),
    #[error("登录回包无效或不完整")]
    InvalidResponse,
    #[error("账号或密码无效")]
    InvalidInput,
    #[error("渠道拒绝登录，请核对账号密码和渠道")]
    Rejected,
    #[error("请先导入女神魅之章渠道包")]
    ChannelProfileMissing,
    #[error("渠道配置读取失败，请重新导入女神魅之章渠道包")]
    ChannelProfileInvalid,
    #[error("该渠道账号启用了 SDK 小号，暂不能自动选择小号")]
    ChannelSmallAccount,
    #[error("登录凭据不完整，未连接游戏网关")]
    InvalidCredentials,
    #[error("区服目录缺失或不完整，未使用旧缓存")]
    InvalidDirectory,
    #[error("登录换票失败或身份不符，未连接网关")]
    IdentityMismatch,
    #[error("目录中没有指定区服")]
    MissingServer,
    #[error("网关拒绝登录或进服")]
    GatewayRejected,
    #[error("所选角色身份已变化，请重新查询")]
    RoleMismatch,
    #[error("进服后未获得有效的新资产")]
    MissingAssets,
    #[error("网关连接中断")]
    Disconnected,
    #[error("{0}")]
    AccountSource(crate::accounts::Error),
    #[error("{0}")]
    AdmittedSource(String),
}

// Not serializable or Debug: credentials never cross the frontend IPC boundary.
pub struct Credentials {
    uid: Zeroizing<String>,
    code: Zeroizing<String>,
    token: Zeroizing<String>,
    h365_confirmed: bool,
    xigu_confirmed: bool,
}

impl Credentials {
    fn new(uid: String, code: String, token: String, h365_confirmed: bool) -> Result<Self, Error> {
        let uid = Zeroizing::new(uid);
        let code = Zeroizing::new(code);
        let token = Zeroizing::new(token);
        if !valid_secret(&uid)
            || ["none", "null", "0"].contains(&uid.to_lowercase().as_str())
            || !valid_secret(&code)
            || !valid_secret(&token)
        {
            return Err(Error::InvalidCredentials);
        }
        Ok(Self {
            uid,
            code,
            token,
            h365_confirmed,
            xigu_confirmed: false,
        })
    }
}

fn valid_secret(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 65535
        && value.trim() == value
        && !value.chars().any(|c| matches!(c, '\0' | '\r' | '\n'))
}

pub fn validate_input(account: &str, password: &str) -> Result<(), Error> {
    if !valid_secret(account)
        || account.len() > 256
        || password.is_empty()
        || password.len() > 4096
        || password.contains('\0')
    {
        return Err(Error::InvalidInput);
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fingerprint {
    pub device_id: String,
    pub idfa: String,
}

pub fn fingerprint(account: &str) -> Fingerprint {
    let hash = md5(format!("nszs-device-2026:{account}"));
    let devices = [
        ("OPPO", "pangu", "PHY110"),
        ("Xiaomi", "sagit", "M2102K1C"),
        ("samsung", "o1s", "SM-G991B"),
        ("HUAWEI", "HWLGE", "LGE-AN00"),
        ("vivo", "PD2183", "V2183A"),
        ("OnePlus", "OP5943", "LE2100"),
        ("realme", "RMX3301", "RMX3301"),
        ("HONOR", "HNBVE", "ANY-AN00"),
        ("motorola", "edge", "XT2201-2"),
        ("google", "redfin", "Pixel 5"),
        ("asus", "ASUS_I005D", "ASUS_I005D"),
        ("nubia", "NX669J", "NX669J"),
    ];
    let (brand, device, model) =
        devices[usize::from_str_radix(&hash[..4], 16).unwrap() % devices.len()];
    Fingerprint {
        device_id: format!("{brand}_{device}({model})-{}", &hash[..8]),
        idfa: hash[8..24].into(),
    }
}

pub(crate) fn md5(value: impl AsRef<[u8]>) -> String {
    use md5::{Digest, Md5};
    format!("{:x}", Md5::digest(value.as_ref()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn credentials_are_strict_and_channels_do_not_silently_fallback() {
        for uid in ["", "0", "null", "none", " 42", "42\n"] {
            assert!(Credentials::new(uid.into(), "code".into(), "token".into(), false).is_err());
        }
        assert!(
            Credentials::new("opaque-uuid".into(), "code".into(), "token".into(), true).is_ok()
        );
        assert!(serde_json::from_str::<Channel>("\"unknown\"").is_err());
        assert_eq!(
            serde_json::from_str::<Channel>("\"gjx\"").unwrap(),
            Channel::Gjx
        );
    }

    #[test]
    fn independent_python_login_bytes_match_all_nine_channels() {
        let fixture: serde_json::Value =
            serde_json::from_str(include_str!("../../../../data/login-fixtures.json")).unwrap();
        let text = |key: &str| fixture[key].as_str().unwrap();
        let account = text("account");
        let fp = fingerprint(account);
        assert_eq!(fp.device_id, fixture["fingerprint"]["device_id"]);
        assert_eq!(fp.idfa, fixture["fingerprint"]["idfa"]);
        let plain = auth::login_plain(account, text("password")).unwrap();
        assert_eq!(plain.as_str(), text("plain"));
        assert_eq!(auth::encrypt(&plain), text("encrypted"));
        for row in fixture["times"].as_array().unwrap() {
            assert_eq!(
                auth::make_t(row["milliseconds"].as_u64().unwrap() as u128).unwrap(),
                row["t"]
            );
        }
        let timestamp = fixture["timestamp"].as_u64().unwrap();
        let credentials = Credentials::new(
            text("uid").into(),
            text("code").into(),
            text("token").into(),
            false,
        )
        .unwrap();
        for row in fixture["gateways"].as_array().unwrap() {
            let channel: Channel = serde_json::from_value(row["channel"].clone()).unwrap();
            let server = directory::Server {
                id: row["serverId"].as_str().unwrap().into(),
                host: "192.0.2.1".parse().unwrap(),
                port: 9472,
                name: "Fixture".into(),
            };
            let bytes = gateway::gateway_body(
                &credentials,
                account,
                channel,
                &server,
                text("salt"),
                timestamp,
            )
            .unwrap();
            assert_eq!(hex::encode(&bytes), row["hex"], "channel {}", channel.id());
        }
        let mut index = 0;
        for row in fixture["signatures"].as_array().unwrap() {
            let command = row["command"].as_u64().unwrap() as u16;
            if crate::transport::needs_signature(command) {
                index += 1;
                assert_eq!(
                    crate::transport::signing_fields(command, index, timestamp as u32),
                    row["fields"]
                );
            } else {
                assert!(row["fields"].is_null());
            }
        }
    }
}
