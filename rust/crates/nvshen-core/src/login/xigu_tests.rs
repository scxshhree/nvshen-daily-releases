use super::*;
use std::io::{Cursor, Write};

fn profile() -> Profile {
    Profile {
        game_id: "45".into(),
        game_appid: "fixture-game".into(),
        game_name: "Fixture".into(),
        access_key: "fixture-channel-key".into(),
        game_url: SDK_ORIGIN.into(),
        promote_id: "17".into(),
        promote_account: "fixture-promoter".into(),
        device_name: "android".into(),
    }
}

fn package(config: &str) -> Cursor<Vec<u8>> {
    let mut archive = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default();
    archive.start_file("AndroidManifest.xml", options).unwrap();
    archive.write_all(b"fixture manifest").unwrap();
    archive.start_file("assets/config.txt", options).unwrap();
    archive.write_all(config.as_bytes()).unwrap();
    archive.finish().unwrap()
}

fn config() -> String {
    serde_json::json!({"game_id":"45","game_appid":"fixture-game","game_name":"Fixture",
        "access_key":"fixture-channel-key","game_url":SDK_ORIGIN,"devicename":"android",
        "is_cloud":"false","s3_url":"https://example.invalid/config"})
    .to_string()
}

#[test]
fn xigu_imports_only_sdk_configuration_and_rejects_another_origin() {
    let parsed = Profile::from_apk(package(&config())).unwrap();
    assert_eq!(parsed.access_key, "fixture-channel-key");
    assert!(parsed.promote_id.is_empty());
    assert!(Profile::from_apk(package(
        &config().replace(SDK_ORIGIN, "https://untrusted.invalid")
    ))
    .is_err());
    assert!(Profile::from_apk(package(&config().replace("https://", "http://"))).is_err());
    assert!(Profile::from_apk(package(&format!(
        "{{\"access_key\":\"override\",{}",
        &config()[1..]
    )))
    .is_err());
    assert!(Profile::from_apk(package(&"x".repeat(MAX_PROFILE_BYTES + 1))).is_err());
    let summary = serde_json::to_value(parsed.summary()).unwrap();
    assert_eq!(
        summary,
        serde_json::json!({"channel":"xigu","gameName":"Fixture"})
    );
}

#[test]
fn xigu_sdk_signs_sorted_values_and_keeps_plain_password_inside_base64_only() {
    let body = profile().login_body("fixture-account", "fixture-password");
    let decoded = STANDARD.decode(body.as_bytes()).unwrap();
    let value: serde_json::Value = serde_json::from_slice(&decoded).unwrap();
    assert_eq!(value["account"], "fixture-account");
    assert_eq!(value["password"], "fixture-password");
    assert_eq!(value["sdk_version"], "1");
    assert_eq!(value["promote_id"], "17");
    assert_eq!(value["game_appid"], "fixture-game");
    assert_eq!(value.as_object().unwrap().len(), 11);
    assert!(value.get("access_key").is_none());
    assert!(!body.contains("fixture-password"));
    let unsigned = format!(
        "fixture-accountandroid{}fixture-game45Fixturefixture-passwordfixture-promoter171",
        super::super::fingerprint("fixture-account").idfa
    );
    let expected = super::super::md5(format!("{unsigned}fixture-channel-key"));
    assert_eq!(value["md5_sign"], expected);
}

#[test]
fn xigu_never_accepts_a_rejection_a_missing_ticket_or_an_unselected_small_account() {
    let raw =
        r#"{"code":200,"data":{"user_id":123,"token":"fixture-ticket","is_open_small_account":0}}"#;
    let accepted = credentials(&STANDARD.encode(raw)).unwrap();
    assert_eq!(accepted.uid.as_str(), "xigu_123");
    assert_eq!(accepted.code.as_str(), "xigu_123");
    assert_eq!(accepted.token.as_str(), "fixture-ticket");
    assert!(accepted.xigu_confirmed);
    for body in [
        raw.replace("200", "403"),
        raw.replace("123", "0"),
        raw.replace("123", "true"),
        raw.replace("fixture-ticket", ""),
        raw.replace("\"is_open_small_account\":0", "\"is_open_small_account\":1"),
        raw.replace(
            "\"is_open_small_account\":0",
            "\"is_open_small_account\":\"1\"",
        ),
        raw.replace(
            "\"is_open_small_account\":0",
            "\"is_open_small_account\":true",
        ),
        raw.replace("\"token\"", "\"other\""),
    ] {
        assert!(credentials(&STANDARD.encode(body)).is_err());
    }
    assert!(credentials(raw).is_err());
    assert!(credentials("not a base64 response").is_err());
    assert_eq!(
        Error::Rejected.to_string(),
        "渠道拒绝登录，请核对账号密码和渠道"
    );
}

#[test]
fn xigu_reads_bounded_walle_attribution_and_rejects_duplicate_payloads() {
    fn signing_block(payloads: &[&[u8]]) -> (Cursor<Vec<u8>>, u64) {
        let mut pairs = Vec::new();
        for value in payloads {
            pairs.extend_from_slice(&(4u64 + value.len() as u64).to_le_bytes());
            pairs.extend_from_slice(&0x7177_7777u32.to_le_bytes());
            pairs.extend_from_slice(value);
        }
        let size = pairs.len() as u64 + 24;
        let mut bytes = size.to_le_bytes().to_vec();
        bytes.extend_from_slice(&pairs);
        bytes.extend_from_slice(&size.to_le_bytes());
        bytes.extend_from_slice(b"APK Sig Block 42");
        let end = bytes.len() as u64;
        (Cursor::new(bytes), end)
    }
    let json =
        br#"{"channel":"17","promote_account":"fixture-promoter","game_appid":"fixture-game"}"#;
    let (input, end) = signing_block(&[json]);
    let fields = apk::channel_values(input, end).unwrap();
    assert_eq!(fields["channel"], "17");
    let (input, end) = signing_block(&[json, json]);
    assert!(apk::channel_values(input, end).is_err());
    let (mut input, end) = signing_block(&[json]);
    input.get_mut()[0] = 0;
    assert!(apk::channel_values(input, end).is_err());
}

#[cfg(windows)]
#[test]
fn xigu_profile_is_encrypted_and_device_transfer_reprotects_it() {
    let source = tempfile::tempdir().unwrap();
    let target = tempfile::tempdir().unwrap();
    profile().install(source.path()).unwrap();
    let original = fs::read(source.path().join(PROFILE_FILE)).unwrap();
    assert!(!String::from_utf8_lossy(&original).contains("fixture-channel-key"));
    let loaded = Profile::load(source.path()).unwrap();
    assert_eq!(loaded.access_key, "fixture-channel-key");
    assert!(matches!(
        Profile::load(target.path()),
        Err(Error::ChannelProfileMissing)
    ));
    let mut vault = crate::migration::SecretVault::default();
    capture(&original, &mut vault).unwrap();
    let moved = restore(&original, &vault).unwrap();
    assert_ne!(original, moved);
    fs::write(target.path().join(PROFILE_FILE), moved).unwrap();
    assert_eq!(
        Profile::load(target.path()).unwrap().access_key,
        "fixture-channel-key"
    );
    assert_eq!(
        fs::read(source.path().join(PROFILE_FILE)).unwrap(),
        original
    );
}

#[tokio::test]
async fn xigu_runs_the_actual_http_login_and_does_not_echo_server_credentials() {
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
    };
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut raw = Vec::new();
        let mut buffer = [0u8; 4096];
        loop {
            let count = socket.read(&mut buffer).await.unwrap();
            assert_ne!(count, 0);
            raw.extend_from_slice(&buffer[..count]);
            assert!(raw.len() < 64 * 1024);
            if let Some(end) = raw.windows(4).position(|value| value == b"\r\n\r\n") {
                let header = std::str::from_utf8(&raw[..end]).unwrap();
                let size: usize = header
                    .lines()
                    .find_map(|line| {
                        line.to_lowercase()
                            .strip_prefix("content-length:")
                            .map(|value| value.trim().parse().unwrap())
                    })
                    .unwrap();
                if raw.len() < end + 4 + size {
                    continue;
                }
                assert!(header.starts_with("POST /sdk/User/user_login HTTP/1.1"));
                let body = STANDARD.decode(&raw[end + 4..end + 4 + size]).unwrap();
                let values: serde_json::Value = serde_json::from_slice(&body).unwrap();
                assert_eq!(values["password"], "fixture-password");
                break;
            }
        }
        let response = STANDARD.encode(r#"{"code":403,"msg":"private account/token from server"}"#);
        socket
            .write_all(
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response}",
                    response.len()
                )
                .as_bytes(),
            )
            .await
            .unwrap();
    });
    let client = AuthClient::new().unwrap();
    let error = match client
        .xigu_at(
            &profile(),
            "fixture-account",
            "fixture-password",
            &origin,
            &CancellationToken::new(),
        )
        .await
    {
        Err(error) => error,
        Ok(_) => panic!("a rejected SDK login cannot issue a game ticket"),
    };
    assert_eq!(error, Error::Rejected);
    assert!(!error.to_string().contains("private"));
    server.await.unwrap();
}

#[tokio::test]
async fn xigu_cancellation_and_missing_profile_never_fall_back_to_plus18() {
    let client = AuthClient::new().unwrap();
    let cancelled = CancellationToken::new();
    cancelled.cancel();
    assert!(matches!(
        client
            .authenticate(
                "fixture-account",
                "fixture-password",
                super::super::Channel::Xigu,
                &cancelled
            )
            .await,
        Err(Error::Cancelled)
    ));
    assert!(matches!(
        client
            .authenticate(
                "fixture-account",
                "fixture-password",
                super::super::Channel::Xigu,
                &CancellationToken::new()
            )
            .await,
        Err(Error::ChannelProfileMissing)
    ));
}

#[cfg(windows)]
#[test]
#[ignore = "requires the operator-supplied channel APK"]
fn xigu_supplied_apk_imports_and_roundtrips_locally() {
    let source = std::env::var_os("NVSHEN_XIGU_APK").expect("NVSHEN_XIGU_APK");
    let profile = Profile::from_apk(fs::File::open(source).unwrap()).unwrap();
    let data = tempfile::tempdir().unwrap();
    profile.install(data.path()).unwrap();
    let readback = Profile::load(data.path()).unwrap();
    assert_eq!(profile.game_appid, readback.game_appid);
    assert!(readback.access_key == profile.access_key);
    assert!(!readback.access_key.is_empty());
}

#[cfg(windows)]
#[tokio::test]
#[ignore = "authorized live SDK account supplied on stdin; no game actions"]
async fn xigu_authorized_live_sdk_login_and_directory() {
    #[derive(serde::Deserialize, zeroize::Zeroize, zeroize::ZeroizeOnDrop)]
    struct Input { account: String, password: String }
    use std::io::Read;
    let mut raw = Zeroizing::new(String::new());
    std::io::stdin().take(16 * 1024).read_to_string(&mut raw).unwrap();
    let input: Input = serde_json::from_str(&raw).expect("invalid protected QA input");
    let apk = std::env::var_os("NVSHEN_XIGU_APK").expect("NVSHEN_XIGU_APK");
    let data = tempfile::tempdir().unwrap();
    Profile::from_apk(fs::File::open(apk).unwrap()).unwrap().install(data.path()).unwrap();
    let client = AuthClient::new().unwrap();
    *client.sdk_root.write().unwrap() = Some(data.path().to_path_buf());
    let cancel = CancellationToken::new();
    let channel = super::super::Channel::Xigu;
    let credentials = client.authenticate(&input.account, &input.password, channel, &cancel)
        .await.unwrap_or_else(|error| panic!("SDK login failed: {error}"));
    assert!(credentials.xigu_confirmed && credentials.uid.starts_with("xigu_"));
    assert!(credentials.code == credentials.uid);
    println!("xigu live: native SDK authentication passed");
    let directory = client.prepare_directory(&credentials, channel, None, &cancel)
        .await.unwrap_or_else(|error| panic!("channel directory failed: {error}"));
    let hints = client.fetch_role_hints(&directory, &credentials, channel, &cancel)
        .await.unwrap_or_else(|error| panic!("channel role hints failed: {error}"));
    println!("xigu live: servers={}, hinted_servers={}", directory.servers.len(), hints.len());
}
