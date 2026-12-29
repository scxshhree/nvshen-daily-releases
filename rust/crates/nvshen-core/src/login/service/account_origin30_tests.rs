use super::*;
use crate::{
    accounts::{AccountGuard, EditAccount, NewAccount, SelectedLogin, Store},
    codec::{encode_fields, frame, Codec},
    login::auth::origin_staged::{self, Pause, Stage},
};
use reqwest::Method;
use serde_json::json;
use std::{net::SocketAddr, sync::Arc, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::Semaphore,
};

const ACCOUNT: &str = "login30-fixture";
#[path="scheduler_manual_action_tests.rs"]
mod scheduler_manual_action_tests;
const PASSWORD: &str = "login30-original-password";
const POLICY: &str =
    "https://github.com/scxshhree/nvshen-daily-releases/releases/latest/download/update-policy.json";
const LICENSE: &str = "https://docs.qq.com/dop-api/opendoc";

struct Library {
    _dir: tempfile::TempDir,
    store: Store,
    path: std::path::PathBuf,
    leases: std::path::PathBuf,
    id: String,
    role: Role,
}

impl Library {
    fn new(channel: Channel) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("accounts-v1.json");
        let store = Store::new(path.clone());
        let role = Role {
            rid: 7,
            server_id: "ns_300".into(),
            name: "login30-bound-role".into(),
            level: 80,
        };
        let saved = store
            .add(
                None,
                NewAccount {
                    account: ACCOUNT.into(),
                    password: Zeroizing::new(PASSWORD.into()),
                    channel,
                    note: "original selection".into(),
                    enabled: true,
                    binding: Some((&role).into()),
                },
            )
            .unwrap();
        Self {
            leases: dir.path().join("leases"),
            id: saved.accounts[0].id.clone(),
            _dir: dir,
            store,
            path,
            role,
        }
    }

    fn select(&self) -> (SelectedLogin, AccountGuard) {
        let snapshot = self.store.snapshot().unwrap();
        let selection = self
            .store
            .select_batch(snapshot.revision.as_deref(), &[self.id.clone()])
            .unwrap();
        let guard = selection.guard_for(&self.id).unwrap().unwrap();
        let (_, selected) = selection.into_iter().next().unwrap();
        (selected, guard)
    }

    fn edit_note(&self) {
        let before = self.store.snapshot().unwrap();
        let row = &before.accounts[0];
        let after = self
            .store
            .edit(
                before.revision.as_deref(),
                &self.id,
                EditAccount {
                    account: row.account.clone(),
                    channel: row.channel,
                    note: "changed while the original request waited".into(),
                    enabled: row.enabled,
                    password: None,
                    clear_binding: false,
                },
            )
            .unwrap();
        assert_ne!(before.revision, after.revision);
    }
}

fn stage(method: Method, url: &str, body: String) -> Stage {
    Stage {
        method,
        url: url.into(),
        status: 200,
        body,
        pause: None,
    }
}

fn policy() -> Stage {
    stage(
        Method::GET,
        POLICY,
        include_str!("../../../../../data/published-update-policy.json").into(),
    )
}

fn query_stages(address: SocketAddr, role: &Role, channel: Channel) -> Vec<Stage> {
    let mut output = vec![
        policy(),
        stage(
            Method::GET,
            LICENSE,
            json!({
                "enabled":true, "allow":[[role.rid,role.server_id]],
                "deny":[], "expire":"", "unknown_policy":"reject",
                "deny_policy":"reject"
            })
            .to_string(),
        ),
    ];
    if channel == Channel::H365 {
        output.push(stage(
            Method::POST,
            "https://api.zuczxt.cn/api/v1/user/login",
            json!({"data":"login30-h365-token"}).to_string(),
        ));
        output.push(stage(
            Method::GET,
            "https://api.zuczxt.cn/api/v1/user/get-user-info",
            json!({"code":0,"data":{"uuid":"42"}}).to_string(),
        ));
    } else {
        let encrypted = crate::login::auth::encrypt(
            &json!({"user_id":42,"code":"login30-code","token":"login30-token"}).to_string(),
        );
        output.push(stage(
            Method::POST,
            "https://tcgap.nszsapi.top/api/user/login",
            json!({"result":true,"data":encrypted}).to_string(),
        ));
    }
    output.extend([
        stage(
            Method::GET,
            "http://api.ybwk.xyz/api.php/local/local/cdn/",
            "{cdn3='login30-salt'}".into(),
        ),
        stage(
            Method::POST,
            "http://api.ybwk.xyz/api/role.php",
            format!(
                "{{data={{server_list={{[1]={{srv_id='ns_300',ip='127.0.0.1',erl_port={},srv_name='fixture'}}}}}}}}",
                address.port()
            ),
        ),
        stage(
            Method::POST,
            "http://api.ybwk.xyz/api.php/pf/sdk/base_info",
            "{error='success',data={code=0,data={openId=42}}}".into(),
        ),
    ]);
    output
}

fn service(library: &Library, http: origin_staged::Transport) -> LoginService {
    let mut service = LoginService::with_lease_root(library.leases.clone()).unwrap();
    service.client = AuthClient::with_origin_staged(http).unwrap();
    service
}

async fn wire(stream: &mut TcpStream) -> Option<u16> {
    let read = async {
        let size = match stream.read_u32().await {
            Ok(size) => size,
            Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => return None,
            Err(error) => panic!("Original gateway read failed: {error}"),
        };
        assert!((2..=4 * 1024 * 1024).contains(&size));
        let command = stream.read_u16().await.unwrap();
        let mut body = vec![0; size as usize - 2];
        stream.read_exact(&mut body).await.unwrap();
        Some(command)
    };
    tokio::time::timeout(Duration::from_secs(15), read)
        .await
        .expect("The original gateway connection did not close")
}

fn reply(command: u16, data: Value) -> Vec<u8> {
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    frame(
        command,
        &encode_fields(&codec.schema.recv[&command.to_string()], &data, 0).unwrap(),
    )
    .unwrap()
}

struct WirePause {
    reached: Semaphore,
    released: Semaphore,
}

impl WirePause {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            reached: Semaphore::new(0),
            released: Semaphore::new(0),
        })
    }
    async fn wait(&self) {
        tokio::time::timeout(Duration::from_secs(15), self.reached.acquire())
            .await
            .expect("The expected native login stage did not start")
            .unwrap()
            .forget();
    }
    fn release(&self) {
        self.released.add_permits(1);
    }
    async fn block(&self) {
        self.reached.add_permits(1);
        tokio::time::timeout(Duration::from_secs(15), self.released.acquire())
            .await
            .expect("The original native login stage was not released")
            .unwrap()
            .forget();
    }
}

async fn pause_at(pause: &Option<(usize, u16, Arc<WirePause>)>, connection: usize, command: u16) {
    if let Some((expected_connection, expected_command, gate)) = pause {
        if connection == *expected_connection && command == *expected_command {
            gate.block().await;
        }
    }
}

fn gateway(
    listener: TcpListener,
    role: Role,
    enter: bool,
    extra_role: bool,
    pause: Option<(usize, u16, Arc<WirePause>)>,
) -> tokio::task::JoinHandle<Vec<Vec<u16>>> {
    tokio::spawn(async move {
        let mut observed = Vec::new();
        for connection in 0..if enter { 2 } else { 1 } {
            let (mut stream, _) = tokio::time::timeout(Duration::from_secs(15), listener.accept())
                .await
                .expect("The expected original gateway connection did not start")
                .unwrap();
            let mut preamble = vec![0; crate::transport::PREAMBLE.len()];
            stream.read_exact(&mut preamble).await.unwrap();
            assert_eq!(preamble, crate::transport::PREAMBLE);
            assert_eq!(wire(&mut stream).await, Some(1197));
            assert_eq!(wire(&mut stream).await, Some(1110));
            let mut commands = vec![1197, 1110];
            pause_at(&pause, connection, 1110).await;
            let mut roles = vec![json!({
                "rid":role.rid,"srv_id":role.server_id,"name":role.name,"lev":role.level
            })];
            if extra_role {
                roles.push(json!({
                    "rid":8,"srv_id":"ns_300","name":"login30-other-role","lev":80
                }));
            }
            stream
                .write_all(&reply(1110, json!({"code":1,"roles":roles})))
                .await
                .unwrap();
            if connection == 0 {
                assert_eq!(wire(&mut stream).await, None);
                observed.push(commands);
                continue;
            }
            match wire(&mut stream).await {
                None => {
                    observed.push(commands);
                    continue;
                }
                Some(command) => assert_eq!(command, 1197),
            }
            commands.push(1197);
            assert_eq!(wire(&mut stream).await, Some(10102));
            commands.push(10102);
            pause_at(&pause, connection, 10102).await;
            stream
                .write_all(&reply(10102, json!({"code":1,"timestamp":1794268800u64})))
                .await
                .unwrap();
            match wire(&mut stream).await {
                None => {
                    observed.push(commands);
                    continue;
                }
                Some(command) => assert_eq!(command, 10300),
            }
            commands.push(10300);
            pause_at(&pause, connection, 10300).await;
            stream
                .write_all(&reply(10302, json!({"lev":80,"coin":700,"activity":10})))
                .await
                .unwrap();
            assert_eq!(wire(&mut stream).await, None);
            observed.push(commands);
        }
        observed
    })
}

fn assert_snapshot_has_no_secret(snapshot: &Snapshot) {
    let serialized = serde_json::to_string(snapshot).unwrap();
    for secret in [
        PASSWORD,
        "password",
        "login30-code",
        "login30-token",
        "dpapi-user-v1",
    ] {
        assert!(!serialized.contains(secret), "{secret}");
    }
}

#[tokio::test]
async fn login30_each_http_stage_rejects_changed_source_before_any_next_request() {
    for channel in [Channel::Gjx, Channel::H365] {
        let count = if channel == Channel::H365 { 7 } else { 6 };
        for changed_at in 0..count {
            let library = Library::new(channel);
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let mut stages = query_stages(listener.local_addr().unwrap(), &library.role, channel);
            assert_eq!(stages.len(), count);
            let gate = Pause::new();
            stages[changed_at].pause = Some(gate.clone());
            let http = origin_staged::Transport::new(stages);
            let service = Arc::new(service(&library, http.clone()));
            let (selected, original) = library.select();
            let worker = service.clone();
            let query = tokio::spawn(async move { worker.query_selected_roles(selected).await });
            gate.wait().await;
            library.edit_note();
            gate.release();
            let error = query.await.unwrap().unwrap_err();
            assert!(
                error.contains("账号资料已变化"),
                "{channel:?}/{changed_at}: {error}"
            );
            assert_eq!(http.completed().1.len(), changed_at + 1);
            assert!(original.recheck().is_err());
            assert!(service.context.lock().await.is_none());
            assert!(service.operation.lock().unwrap().is_none());
            assert_snapshot_has_no_secret(&service.snapshot().await);
            assert!(
                tokio::time::timeout(Duration::from_millis(30), listener.accept())
                    .await
                    .is_err()
            );
        }
    }
}

#[tokio::test]
async fn login30_http_refusal_reports_stage_and_stops_before_gateway() {
    for (channel, index, label) in [
        (Channel::Gjx, 2, "渠道登录"),
        (Channel::H365, 2, "渠道登录"),
        (Channel::Gjx, 5, "读取区服目录"),
    ] {
        let library = Library::new(channel);
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut stages = query_stages(listener.local_addr().unwrap(), &library.role, channel);
        stages[index].status = 403;
        stages[index].body = "private-response-body".into();
        let http = origin_staged::Transport::new(stages);
        let service = service(&library, http.clone());
        let (selected, original) = library.select();
        let error = service.query_selected_roles(selected).await.unwrap_err();
        assert_eq!(error, format!("{label}：登录服务返回 HTTP 403"));
        assert_eq!(http.completed().1.len(), index + 1);
        assert!(original.recheck().is_ok());
        assert!(service.context.lock().await.is_none());
        assert!(service.operation.lock().unwrap().is_none());
        assert!(
            tokio::time::timeout(Duration::from_millis(30), listener.accept())
                .await
                .is_err()
        );
    }
}

#[tokio::test]
async fn login30_discovery_reply_cannot_publish_a_role_after_source_edit() {
    let library = Library::new(Channel::Gjx);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let http = origin_staged::Transport::new(query_stages(
        listener.local_addr().unwrap(),
        &library.role,
        Channel::Gjx,
    ));
    let gate = WirePause::new();
    let peer = gateway(
        listener,
        library.role.clone(),
        false,
        false,
        Some((0, 1110, gate.clone())),
    );
    let service = Arc::new(service(&library, http.clone()));
    let (selected, original) = library.select();
    let worker = service.clone();
    let query = tokio::spawn(async move { worker.query_selected_roles(selected).await });
    gate.wait().await;
    library.edit_note();
    gate.release();
    assert!(query.await.unwrap().unwrap_err().contains("账号资料已变化"));
    assert!(service.context.lock().await.is_none());
    assert!(original.recheck().is_err());
    assert_eq!(peer.await.unwrap(), vec![vec![1197, 1110]]);
    assert_eq!(http.completed().0, 0);
}

#[tokio::test]
async fn login30_each_native_entry_wait_stops_the_next_stage_on_source_edit() {
    for changed_command in [1110, 10102, 10300] {
        let library = Library::new(Channel::Gjx);
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut stages = query_stages(listener.local_addr().unwrap(), &library.role, Channel::Gjx);
        stages.push(policy());
        let http = origin_staged::Transport::new(stages);
        let gate = WirePause::new();
        let peer = gateway(
            listener,
            library.role.clone(),
            true,
            false,
            Some((1, changed_command, gate.clone())),
        );
        let service = Arc::new(service(&library, http.clone()));
        let (selected, original) = library.select();
        let snapshot = service.query_selected_roles(selected).await.unwrap();
        let generation = snapshot.generation;
        let role = library.role.clone();
        let worker = service.clone();
        let entry =
            tokio::spawn(async move { worker.enter(generation, role.rid, role.server_id).await });
        gate.wait().await;
        library.edit_note();
        gate.release();
        let error = entry.await.unwrap().unwrap_err();
        assert!(
            error.contains("账号资料已变化"),
            "{changed_command}: {error}"
        );
        {
            let context = service.context.lock().await;
            let context = context.as_ref().unwrap();
            assert!(context.account_guard.as_ref().unwrap().same(&original));
            assert!(context.session.is_none());
            assert!(context.selected.is_none());
            assert_eq!(context.password.as_str(), PASSWORD);
        }
        original
            .require_original(ACCOUNT, "gjx", &library.role)
            .unwrap();
        assert!(original.recheck().is_err());
        let observed = peer.await.unwrap();
        let expected = match changed_command {
            1110 => vec![1197, 1110],
            10102 => vec![1197, 1110, 1197, 10102],
            10300 => vec![1197, 1110, 1197, 10102, 10300],
            _ => unreachable!(),
        };
        assert_eq!(observed, vec![vec![1197, 1110], expected]);
        assert_eq!(http.completed().0, 0);
    }
}

#[tokio::test]
async fn login30_selected_login_keeps_its_secret_exact_binding_and_original_owner() {
    let library = Library::new(Channel::Gjx);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut stages = query_stages(listener.local_addr().unwrap(), &library.role, Channel::Gjx);
    stages.push(policy());
    let http = origin_staged::Transport::new(stages);
    let peer = gateway(listener, library.role.clone(), true, true, None);
    let service = service(&library, http.clone());
    let (selected, original) = library.select();
    let snapshot = service.query_selected_roles(selected).await.unwrap();
    assert_eq!(snapshot.roles.len(), 2);
    assert!(service
        .enter(snapshot.generation, 8, "ns_300".into())
        .await
        .unwrap_err()
        .contains("账号资料已变化"));
    let connected = service
        .enter(
            snapshot.generation,
            library.role.rid,
            library.role.server_id.clone(),
        )
        .await
        .unwrap();
    assert!(connected.connected);
    assert_eq!(connected.selected.as_ref(), Some(&library.role));
    assert_snapshot_has_no_secret(&connected);
    {
        let context = service.context.lock().await;
        let context = context.as_ref().unwrap();
        assert!(context.account_guard.as_ref().unwrap().same(&original));
        assert_eq!(context.account.as_str(), ACCOUNT);
        assert_eq!(context.password.as_str(), PASSWORD);
    }
    let body = http.request_body(2);
    let form = reqwest::Url::parse(&format!(
        "http://fixture.invalid/?{}",
        std::str::from_utf8(&body).unwrap()
    ))
    .unwrap();
    let encrypted = form.query_pairs().find(|(key, _)| key == "data").unwrap().1;
    let plain = crate::login::auth::decrypt(&encrypted).unwrap();
    let value: Value = serde_json::from_str(&plain).unwrap();
    assert_eq!(value["username"], ACCOUNT);
    assert_eq!(value["password"], PASSWORD);
    library.edit_note();
    assert!(service
        .reconnect(true)
        .await
        .unwrap_err()
        .contains("账号资料已变化"));
    assert_eq!(http.completed().0, 0);
    service.disconnect().await;
    assert_eq!(
        peer.await.unwrap(),
        vec![vec![1197, 1110], vec![1197, 1110, 1197, 10102, 10300]]
    );
}

#[tokio::test]
async fn refused_role_switch_keeps_the_connected_role_and_lease() {
    use crate::login::lease::Lease;

    for target_is_authorized in [false, true] {
        let library = Library::new(Channel::Gjx);
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut stages = query_stages(listener.local_addr().unwrap(), &library.role, Channel::Gjx);
        if target_is_authorized {
            stages[1].body = json!({
                "enabled":true, "allow":[[library.role.rid,library.role.server_id],[8,"ns_300"]],
                "deny":[], "unknown_policy":"reject", "deny_policy":"reject"
            }).to_string();
        }
        stages.extend([policy(), policy()]);
        let http = origin_staged::Transport::new(stages);
        let peer = gateway(listener, library.role.clone(), true, true, None);
        let service = service(&library, http.clone());
        let found = service.query_roles(
            ACCOUNT.into(), PASSWORD.into(), Channel::Gjx, Some("ns_300".into()),
        ).await.unwrap();
        let target = found.roles.iter().find(|role| role.rid == 8).unwrap();
        let connected = service.enter(found.generation, library.role.rid, library.role.server_id.clone())
            .await.unwrap();
        assert!(connected.connected);
        let scope = || service.manual_spending_scope(
            service.operation_revision(), found.generation, library.role.rid, &library.role.server_id,
        ).unwrap();
        let original_scope = scope();
        let target_lease = target_is_authorized.then(|| {
            Lease::role(&library.leases, target.rid, &target.server_id).unwrap()
        });

        let error = service.enter(found.generation, target.rid, target.server_id.clone())
            .await.unwrap_err();
        if target_is_authorized {
            assert!(error.contains("正在其他窗口中使用"), "{error}");
        } else {
            assert_eq!(error, crate::policy::license::Error::Denied.to_string());
        }
        let retained = service.snapshot().await;
        assert!(retained.connected);
        assert_eq!(retained.selected.as_ref(), Some(&library.role));
        assert_eq!(retained.assets, connected.assets);
        assert_eq!(scope(), original_scope, "the original socket must remain usable");
        assert!(Lease::role(&library.leases, library.role.rid, &library.role.server_id).is_err());
        if target_lease.is_some() {
            assert!(Lease::role(&library.leases, target.rid, &target.server_id).is_err());
        }
        drop(target_lease);
        assert!(Lease::role(&library.leases, target.rid, &target.server_id).is_ok());
        assert_eq!(http.completed().0, 0);
        service.disconnect().await;
        assert_eq!(peer.await.unwrap(), [vec![1197, 1110], vec![1197, 1110, 1197, 10102, 10300]]);
    }
}

#[tokio::test]
async fn busy_saved_account_query_keeps_the_connected_role_and_leases() {
    use crate::login::lease::Lease;

    const OTHER: &str = "login30-other-account";
    let library = Library::new(Channel::Gjx);
    let other_role = Role { rid: 8, name: "Other role".into(), ..library.role.clone() };
    let before = library.store.snapshot().unwrap();
    let saved = library.store.add(before.revision.as_deref(), NewAccount {
        account: OTHER.into(),
        password: Zeroizing::new("login30-other-password".into()),
        channel: Channel::Gjx,
        note: String::new(),
        enabled: true,
        binding: Some((&other_role).into()),
    }).unwrap();
    let other_id = saved.accounts.iter().find(|row| row.account == OTHER).unwrap().id.clone();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut stages = query_stages(listener.local_addr().unwrap(), &library.role, Channel::Gjx);
    stages.push(policy());
    let http = origin_staged::Transport::new(stages);
    let peer = gateway(listener, library.role.clone(), true, true, None);
    let service = service(&library, http.clone());
    let (selected, _) = library.select();
    let found = service.query_original_saved_roles(selected).await.unwrap();
    let connected = service.enter(found.generation, library.role.rid, library.role.server_id.clone())
        .await.unwrap();
    assert!(connected.connected);
    let before_requests = http.completed();

    let target_lease = Lease::account(&library.leases, OTHER, Channel::Gjx).unwrap();
    let selection = library.store.select_batch(saved.revision.as_deref(), &[other_id]).unwrap();
    let (_, target) = selection.into_iter().next().unwrap();
    let error = service.query_original_saved_roles(target).await.unwrap_err();
    assert!(error.contains("正在其他窗口中使用"), "{error}");
    let retained = service.snapshot().await;
    assert!(retained.connected);
    assert_eq!(retained.generation, connected.generation);
    assert_eq!(retained.selected, connected.selected);
    assert_eq!(retained.assets, connected.assets);
    assert!(Lease::account(&library.leases, ACCOUNT, Channel::Gjx).is_err());
    assert!(Lease::role(&library.leases, library.role.rid, &library.role.server_id).is_err());
    assert_eq!(http.completed(), before_requests);
    drop(target_lease);
    service.disconnect().await;
    assert!(Lease::account(&library.leases, ACCOUNT, Channel::Gjx).is_ok());
    assert!(Lease::role(&library.leases, library.role.rid, &library.role.server_id).is_ok());
    assert_eq!(peer.await.unwrap(), [vec![1197, 1110], vec![1197, 1110, 1197, 10102, 10300]]);
}

#[tokio::test]
async fn login30_temporary_foreground_query_and_explicit_save_material_do_not_save_accounts() {
    let library = Library::new(Channel::Gjx);
    let original = std::fs::read(&library.path).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let http = origin_staged::Transport::new(query_stages(
        listener.local_addr().unwrap(),
        &library.role,
        Channel::Gjx,
    ));
    let peer = gateway(listener, library.role.clone(), false, false, None);
    let service = service(&library, http.clone());
    let snapshot = service
        .query_roles(
            ACCOUNT.into(),
            "login30-temporary-password".into(),
            Channel::Gjx,
            Some("ns_300".into()),
        )
        .await
        .unwrap();
    assert!(service
        .context
        .lock()
        .await
        .as_ref()
        .unwrap()
        .account_guard
        .is_none());
    let material = service
        .account_for_explicit_save(snapshot.generation)
        .await
        .unwrap();
    assert_eq!(material.password.as_str(), "login30-temporary-password");
    assert_eq!(std::fs::read(&library.path).unwrap(), original);
    let saved = library.store.snapshot().unwrap();
    assert_eq!(saved.accounts.len(), 1);
    assert_eq!(saved.accounts[0].id, library.id);
    assert_eq!(http.completed().0, 0);
    assert_eq!(peer.await.unwrap(), vec![vec![1197, 1110]]);
    service.disconnect().await;
}


fn selected_query_future_bytes<F,Fut>(_:F)->usize
where F:FnOnce(&'static LoginService,SelectedLogin)->Fut,
    Fut:std::future::Future<Output=Result<Snapshot,String>>+Send {
    std::mem::size_of::<Fut>()
}
#[test]
fn saved_query_heap_boundary_keeps_both_selected_public_wrapper_futures_small(){
    for(name,size)in [
        ("query_selected_roles",selected_query_future_bytes(LoginService::query_selected_roles)),
        ("query_original_saved_roles",selected_query_future_bytes(LoginService::query_original_saved_roles)),
    ]{
        eprintln!("SAVED_QUERY_HEAP_LAYOUT {name} bytes={size}");
        assert!(size<=16*1024,"selected public wrapper embeds the complete auth/query future: {name} {size}");
    }
}
#[tokio::test(flavor="current_thread")]
async fn saved_query_heap_default_stack_original_public_selection_real_tcp_and_close(){
    // Runtime/test default thread stack, no ThreadBuilder stack_size override.
    let library=Library::new(Channel::Gjx);let before=std::fs::read(&library.path).unwrap();
    let listener=TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut stages=query_stages(listener.local_addr().unwrap(),&library.role,Channel::Gjx);stages.push(policy());
    let http=origin_staged::Transport::new(stages);
    let peer=gateway(listener,library.role.clone(),true,true,None);
    let service=service(&library,http.clone());let(selected,original)=library.select();
    let snapshot=service.query_original_saved_roles(selected).await.unwrap();
    assert_eq!(snapshot.roles, vec![library.role.clone()]);
    assert_eq!(service.snapshot().await.roles, snapshot.roles);
    assert!(!snapshot.connected && snapshot.selected.is_none());
    let entered=service.enter(snapshot.generation,library.role.rid,library.role.server_id.clone()).await.unwrap();
    assert!(entered.connected);assert_eq!(entered.selected.as_ref(),Some(&library.role));
    {
        let context=service.context.lock().await;let context=context.as_ref().unwrap();
        assert!(context.account_guard.as_ref().unwrap().same(&original));
        assert_eq!(context.password.as_str(),PASSWORD);
    }
    service.disconnect().await;let after=service.snapshot().await;
    assert!(!after.connected&&after.selected.is_none());assert!(service.operation.lock().unwrap().is_none());
    assert_eq!(std::fs::read(&library.path).unwrap(),before);original.recheck().unwrap();
    assert_eq!(http.completed().0,0);
    assert_eq!(peer.await.unwrap(),vec![vec![1197,1110],vec![1197,1110,1197,10102,10300]]);
    assert!(!library.path.parent().unwrap().join("free-rewards-v1.sqlite3").exists());
}

#[tokio::test(flavor = "current_thread")]
async fn saved_query_uses_account_hint_without_entering_mismatched_binding() {
    let library = Library::new(Channel::Gjx);
    let old_gateway = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let merged_gateway = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let old_addr = old_gateway.local_addr().unwrap();
    let merged_addr = merged_gateway.local_addr().unwrap();
    let mut wrong = library.role.clone();
    wrong.name = "wrong-same-rid-and-server".into();
    let old = gateway(old_gateway, wrong, false, true, None);
    let merged = gateway(merged_gateway, library.role.clone(), true, true, None);
    let mut stages = query_stages(old_addr, &library.role, Channel::Gjx);
    stages[4].body = format!(
        "{{data={{server_list={{[1]={{srv_id='ns_300',ip='127.0.0.1',erl_port={},srv_name='original'}},[2]={{srv_id='ns_471',ip='127.0.0.1',erl_port={},srv_name='merged'}}}}}}}}",
        old_addr.port(), merged_addr.port()
    );
    stages.push(stage(
        Method::POST,
        "http://api.ybwk.xyz/api/role_list.php",
        "{msg='info',data={role_list={{srv_id='ns_300'},{srv_id='ns_471'}}}}".into(),
    ));
    stages.push(policy());
    let http = origin_staged::Transport::new(stages);
    let service = service(&library, http.clone());
    let (selected, original) = library.select();
    let found = service.query_original_saved_roles(selected).await.unwrap();
    assert_eq!(found.roles, [library.role.clone()]);
    assert!(!found.connected);
    let entered = service.enter(found.generation, library.role.rid, library.role.server_id.clone())
        .await.unwrap();
    assert_eq!(entered.selected.as_ref(), Some(&library.role));
    service.disconnect().await;
    original.recheck().unwrap();
    assert_eq!(http.completed().0, 0);
    assert_eq!(old.await.unwrap(), [vec![1197, 1110]]);
    assert_eq!(merged.await.unwrap(), [vec![1197, 1110], vec![1197, 1110, 1197, 10102, 10300]]);
}


fn public_role_future_bytes<F,Fut>(_:F)->usize
where F:FnOnce(&'static LoginService,u64,u32,String)->Fut {std::mem::size_of::<Fut>()}
fn public_task_future_bytes<F,Fut>(_:F)->usize
where F:FnOnce(&'static LoginService,Vec<String>,u64,u32,String,crate::tasks::ExecutionAdmission)->Fut {std::mem::size_of::<Fut>()}
fn public_reward_future_bytes<F,Fut>(_:F)->usize
where F:FnOnce(&'static LoginService,Vec<String>,u64,u32,String,crate::tasks::Admission)->Fut {std::mem::size_of::<Fut>()}
#[test]
fn saved_public_entry_heap_role_and_task_futures_do_not_embed_native_dispatchers(){
    let rows=[
        ("enter",public_role_future_bytes(LoginService::enter)),
        ("run_tasks",public_reward_future_bytes(LoginService::run_tasks)),
        ("run_admitted_tasks",public_task_future_bytes(LoginService::run_admitted_tasks)),
        ("run_prepared_tasks",public_task_future_bytes(LoginService::run_prepared_tasks)),
        ("run_admitted_daily_tasks180",public_task_future_bytes(LoginService::run_admitted_daily_tasks180)),
    ];
    for(name,size)in rows{
        eprintln!("SAVED_PUBLIC_HEAP_LAYOUT {name} bytes={size}");
        assert!(size<=16*1024,"public wrapper embeds another unselected native future: {name} {size}");
    }
}
#[tokio::test(flavor="current_thread")]
async fn saved_public_entry_heap_unconnected_dispatch_polls_original_body_and_releases_operation(){
    let root=tempfile::tempdir().unwrap();let path=root.path().join("never-created/free-rewards-v1.sqlite3");
    let service=LoginService::with_lease_root(root.path().join("leases")).unwrap();
    let admission=crate::tasks::Admission{journal_path:path.clone(),legacy_source:None,params:Default::default()};
    let error=service.run_tasks(vec!["resources".into()],7,7,"ns_300".into(),admission.clone()).await.unwrap_err();
    assert!(error.contains("任务连接已变化"),"{error}");assert!(service.operation.lock().unwrap().is_none());
    let settings=crate::settings::Store::new(root.path().join("settings.protected"));
    let original=crate::tasks::ExecutionAdmission::load(&settings,None,&path).unwrap();
    for prepared in [false,true]{
        let error=if prepared {service.run_prepared_tasks(vec!["resources".into()],7,7,"ns_300".into(),original.clone()).await}
            else {service.run_admitted_tasks(vec!["resources".into()],7,7,"ns_300".into(),original.clone()).await}.unwrap_err();
        assert!(error.contains("任务连接已变化"),"{error}");assert!(service.operation.lock().unwrap().is_none());
    }
    let before=service.generation.load(Ordering::SeqCst);
    let error=service.run_tasks(vec!["not-a-task".into()],7,7,"ns_300".into(),admission).await.unwrap_err();
    assert!(error.contains("任务"));assert_eq!(service.generation.load(Ordering::SeqCst),before);
    assert!(!path.exists());assert_eq!(std::fs::read_dir(root.path()).unwrap().count(),0);
}
#[test]
fn saved_public_entry_heap_one_mib_subprocess_queries_enters_and_polls_tasks_without_stack_override(){
    const CHILD:&str="NVSHEN_SAVED_PUBLIC_HEAP_ONE_MIB_CHILD";
    if std::env::var_os(CHILD).is_some(){
        // This child process lowers its libtest worker budget to the Windows
        // executable's one-MiB main budget. It does not enlarge any OS stack.
        saved_query_heap_default_stack_original_public_selection_real_tcp_and_close();
        saved_public_entry_heap_unconnected_dispatch_polls_original_body_and_releases_operation();
        return;
    }
    use std::os::windows::process::CommandExt;
    let test=std::thread::current().name().expect("owning exact test name").to_owned();
    let output=std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact",&test,"--nocapture","--test-threads=1"])
        .env(CHILD,"1").env("RUST_MIN_STACK","1048576")
        .creation_flags(0x08000000).output().unwrap();
    assert!(output.status.success(),"one-MiB original public path failed: exit={:?} stdout={} stderr={}",
        output.status.code(),String::from_utf8_lossy(&output.stdout),String::from_utf8_lossy(&output.stderr));
    assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed"));
}

const FREE_ALIAS_ACCOUNT: &str = "login30-disabled-alias";
const FREE_ALIAS_NOW: u32 = 1794268800;

fn add_free_alias(library: &Library, account: &str, role: &Role, enabled: bool) -> String {
    let before = library.store.snapshot().unwrap();
    let saved = library.store.add(before.revision.as_deref(), NewAccount {
        account: account.into(), password: Zeroizing::new(PASSWORD.into()),
        channel: Channel::Gjx, note: "exact role alias exclusion".into(), enabled,
        binding: Some(role.into()),
    }).unwrap();
    saved.accounts.iter().find(|row| row.account == account).unwrap().id.clone()
}

fn free_alias_source(library: &Library, pending: bool) -> (std::path::PathBuf, Vec<u8>, Vec<u8>) {
    let source = library._dir.path().join("old-source");
    std::fs::create_dir(&source).unwrap();
    let identity = crate::spending::identity(FREE_ALIAS_ACCOUNT,"gjx",7,"ns_300").unwrap();
    let state = serde_json::to_vec(&json!({"schema":1,"enabled":false,"roles":{
        identity:{"daily_state":if pending {"reserved"}else{"done"},"day":1}
    }})).unwrap();
    let lock = b"original Present caretaker lock".to_vec();
    std::fs::write(source.join("unattended.json"), &state).unwrap();
    std::fs::write(source.join("unattended.lock"), &lock).unwrap();
    std::fs::write(source.join("task_params.json"), serde_json::to_vec(&json!({
        "sign":{"dry_run":false},
        "giftcode":{"dry_run":false,"codes":"ALIAS-COMPAT","codes_file":""}
    })).unwrap()).unwrap();
    (source,state,lock)
}

fn free_alias_execution(library: &Library, source: &std::path::Path) -> crate::tasks::ExecutionAdmission {
    let store = crate::settings::Store::new(library._dir.path().join("free-settings.protected"));
    let saved = store.import_folder(None,source).unwrap();
    crate::tasks::ExecutionAdmission::load(&store,saved.revision.as_deref(),
        &library._dir.path().join("free-rewards-v1.sqlite3")).unwrap()
}

// A separate sibling of gateway: existing account-origin fixtures still close
// after entry; these exercise the real public saved free-reward producer too.
#[derive(Clone, Copy, PartialEq, Eq)]
enum FreeAliasScenario {
    Normal,
    LostMailAck,
    ResourceTail,
    Orderact { drop_level_ack: bool },
    LegacyCare { change_dispatch: bool, cross_day: bool },
}

pub(crate) struct LobbyOrderactPeer {
    reads: Vec<Value>,
    writes: Vec<Value>,
    observed_writes: usize,
}

impl LobbyOrderactPeer {
    pub(crate) fn new() -> Self {
        let contract: Value = serde_json::from_str(include_str!("../../../../../data/new-order-contract.json")).unwrap();
        let fixture = contract["cases"].as_array().unwrap().iter()
            .find(|row| row["name"] == "task-normal").unwrap();
        let (writes, reads) = fixture["transcript"].as_array().unwrap().iter().cloned()
            .partition(|row| matches!(row["command"].as_u64(), Some(28702 | 28704)));
        Self { reads, writes, observed_writes: 0 }
    }

    pub(crate) fn state(&self, command: u16, body: &Value) -> Value {
        assert_eq!(*body, json!({}));
        self.reads.iter().filter(|row| row["command"] == command).nth(self.observed_writes)
            .unwrap_or_else(|| panic!("unexpected orderact status {command}")).get("reply").unwrap().clone()
    }

    pub(crate) fn write(&mut self, command: u16, body: &Value) -> Value {
        let row = &self.writes[self.observed_writes];
        assert_eq!(row["command"], command);
        assert_eq!(&row["values"], body);
        self.observed_writes += 1;
        row["reply"].clone()
    }
}

fn free_alias_gateway(listener: TcpListener, role: Role, now: u32)
    -> tokio::task::JoinHandle<Vec<u16>> {
    free_alias_gateway_with_scenario(listener, role, now, FreeAliasScenario::Normal)
}

fn free_alias_gateway_with_scenario(listener: TcpListener, role: Role, now: u32, scenario: FreeAliasScenario)
    -> tokio::task::JoinHandle<Vec<u16>> {
    tokio::spawn(async move {
        let codec = Codec::new(crate::PROTOCOL).unwrap();
        let anchor = std::time::Instant::now();
        for connection in 0..2 {
            let (mut stream,_) = tokio::time::timeout(Duration::from_secs(15),listener.accept()).await.unwrap().unwrap();
            let mut preamble = vec![0;crate::transport::PREAMBLE.len()];
            stream.read_exact(&mut preamble).await.unwrap();
            assert_eq!(preamble,crate::transport::PREAMBLE);
            assert_eq!(wire(&mut stream).await,Some(1197));
            assert_eq!(wire(&mut stream).await,Some(1110));
            stream.write_all(&reply(1110,json!({"code":1,"roles":[{
                "rid":role.rid,"srv_id":role.server_id,"name":role.name,"lev":role.level
            }]}))).await.unwrap();
            if connection == 0 { assert_eq!(wire(&mut stream).await,None); continue; }
            assert_eq!(wire(&mut stream).await,Some(1197));
            assert_eq!(wire(&mut stream).await,Some(10102));
            stream.write_all(&reply(10102,json!({"code":1,"timestamp":now}))).await.unwrap();
            assert_eq!(wire(&mut stream).await,Some(10300));
            let mut role_data: Value = codec.schema.recv["10301"].iter().map(|field| {
                (field.name.clone(),match field.kind.as_str(){"string"=>json!(""),"array"=>json!([]),_=>json!(0)})
            }).collect();
            role_data["rid"]=json!(role.rid); role_data["srv_id"]=json!(role.server_id);
            role_data["name"]=json!(role.name); role_data["lev"]=json!(role.level);
            // Public enter's timestamp already supplies a reusable native clock.
            // Publish the actual role before completing initialization instead
            // of waiting for a heartbeat that a fresh task need not send.
            let mut initialized=reply(10301,role_data.clone());
            let initial_energy = if scenario == FreeAliasScenario::ResourceTail { 7_500 } else { 9_500 };
            let assets = json!({
                "lev":80,"coin":700,"activity":10,"energy":initial_energy,"energy_max":10_000,
            });
            initialized.extend(reply(10302, assets.clone()));
            stream.write_all(&initialized).await.unwrap();
            if let FreeAliasScenario::LegacyCare { change_dispatch, cross_day } = scenario {
                return legacy_care_gameplay(
                    &mut stream, now, || now + anchor.elapsed().as_secs() as u32,
                    role_data, change_dispatch, cross_day,
                ).await;
            }
            return free_alias_gameplay(&mut stream, now, || now + anchor.elapsed().as_secs() as u32, scenario, assets).await;
        }
        unreachable!("the entry connection must follow role listing")
    })
}

pub(crate) async fn lobby_resource_tail_peer(
    peer: &mut TcpStream,
    now: u32,
    clock: impl Fn() -> u32,
    assets: Value,
) {
    let observed = free_alias_gameplay(peer, now, clock, FreeAliasScenario::ResourceTail, assets).await;
    assert_eq!(
        observed.into_iter().filter(|command| matches!(*command, 13018 | 10802 | 14101 | 23607 | 13317 | 13334)).collect::<Vec<_>>(),
        [13018, 10802, 14101, 23607, 13334],
    );
}

pub(crate) fn lobby_resource_options() -> [(&'static str, Value); 5] {
    [
        ("hangji", json!({"dry_run": false})),
        ("mail", json!({"dry_run": false})),
        ("sign", json!({"dry_run": false})),
        ("goldtouch", json!({"dry_run": false, "do_base": true})),
        ("friendenergy", json!({"dry_run": false, "onekey": false, "agree": true})),
    ]
}

async fn free_alias_gameplay(
    stream: &mut TcpStream,
    now: u32,
    clock: impl Fn() -> u32,
    scenario: FreeAliasScenario,
    mut assets: Value,
) -> Vec<u16> {
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    let mut observed = Vec::new();
    let mut signs = 0;
    let mut mail_claimed = false;
    let mut idle_claimed = false;
    let mut free_gold_used = false;
    let mut friend_accepted = false;
    let friend = json!({"rid": 90, "srv_id": "ns_300"});
    let mut orderact = matches!(scenario, FreeAliasScenario::Orderact { .. }).then(LobbyOrderactPeer::new);
    loop {
        let length = match tokio::time::timeout(Duration::from_secs(15), stream.read_u32()).await.unwrap() {
            Ok(length) => length,
            Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(error) => panic!("free alias gateway read: {error}"),
        };
        assert!((2..=4*1024*1024).contains(&length));
        let mut bytes = vec![0; length as usize];
        stream.read_exact(&mut bytes).await.unwrap();
        let command = u16::from_be_bytes([bytes[0], bytes[1]]);
        let mut used = 0;
        let body = crate::codec::decode_fields(&codec.schema.send[&command.to_string()], &bytes[2..], &mut used, 0).unwrap();
        assert_eq!(used, bytes.len() - 2);
        if command == 1197 { continue; }
        observed.push(command);
        let data = match command {
            1199 => json!({"time":clock()}),
            10924 if orderact.is_some() => {
                assert_eq!(body, json!({}));
                json!({"act_list": [{"id": 617, "status": 1, "int_args": [], "ext_args": []}]})
            }
            28700 | 28703 | 28706 if orderact.is_some() => orderact.as_ref().unwrap().state(command, &body),
            28702 | 28704 if orderact.is_some() => {
                let ack = orderact.as_mut().unwrap().write(command, &body);
                if command == 28704 && scenario == (FreeAliasScenario::Orderact { drop_level_ack: true }) {
                    stream.shutdown().await.unwrap();
                    break;
                }
                ack
            }
            14100 => json!({"day":7+signs,"status":if signs==0{0}else{1}}),
            10800 => json!({"mail":[{
                "id":10,"srv_id":"ns_300","status":if mail_claimed{2}else{0},
                "has_items":u8::from(!mail_claimed)
            }]}),
            10802 => {
                assert_eq!(body, json!({}));
                assert!(!mail_claimed);
                mail_claimed = true;
                if scenario == FreeAliasScenario::LostMailAck { continue; }
                json!({"ids":[{"id":10,"srv_id":"ns_300"}]})
            },
            13017 if idle_claimed => json!({"hook_time":0,"list":[]}),
            13017 => json!({"hook_time":600,"list":[{"bid":7,"num":100}]}),
            13018 => {
                assert_eq!(body, json!({}));
                assert!(!idle_claimed);
                idle_claimed = true;
                let mut claimed = reply(13018, json!({"code":1,"msg":""}));
                assets["energy"] = json!(assets["energy"].as_u64().unwrap() + 100);
                claimed.extend(reply(10302, assets.clone()));
                stream.write_all(&claimed).await.unwrap();
                continue;
            },
            10926 => json!({"time":0,"list":[]}),
            14101 => {
                assert_eq!(body, json!({}));
                signs += 1;
                json!({"code":1,"msg":"","day":7+signs,"status":1})
            },
            23606 if scenario == FreeAliasScenario::ResourceTail => json!({"ref_time": now, "camp_type": 0, "list": [
                {"id": 1, "price": 0, "gain": 100, "num": u8::from(free_gold_used), "max": 1},
                {"id": 2, "price": 20, "gain": 200, "num": 0, "max": 10},
                {"id": 3, "price": 50, "gain": 500, "num": 0, "max": 10}
            ]}),
            23607 if scenario == FreeAliasScenario::ResourceTail => {
                assert_eq!(body, json!({"id": 1}));
                assert!(!free_gold_used);
                free_gold_used = true;
                json!({"code": 1, "id": 1})
            },
            13300 if scenario == FreeAliasScenario::ResourceTail => json!({"present_count": 0, "draw_count": 0, "draw_all": 0,
                "friend_list": if friend_accepted {
                    vec![json!({"rid": friend["rid"], "srv_id": friend["srv_id"], "is_present": 0, "is_draw": 0})]
                } else { Vec::new() }}),
            13311 if scenario == FreeAliasScenario::ResourceTail => {
                json!({"friend_req_list": if friend_accepted { Vec::new() } else { vec![friend.clone()] }})
            },
            13334 if scenario == FreeAliasScenario::ResourceTail => {
                assert_eq!(body, json!({"role_ids": [friend]}));
                assert!(!friend_accepted);
                friend_accepted = true;
                body
            },
            10945 => {
                assert!(body["card_id"].as_str().is_some());
                json!({"code":1,"msg":"fixture accepted"})
            },
            _ => panic!("unexpected free alias gameplay command {command}"),
        };
        stream.write_all(&reply(command, data)).await.unwrap();
    }
    observed
}

async fn legacy_care_gameplay(
    stream: &mut TcpStream,
    now: u32,
    clock: impl Fn() -> u32,
    role: Value,
    change_dispatch: bool,
    cross_day: bool,
) -> Vec<u16> {
    let mut observed = Vec::new();
    let mut dispatch_reads = 0;
    let mut claimed_observed = false;
    while let Some(command) = wire(stream).await {
        observed.push(command);
        let (expected, value) = match command {
            1197 => continue,
            1199 => (1199, json!({"time": clock() + if cross_day && claimed_observed { 86400 } else { 0 }})),
            10300 => (10301, role.clone()),
            21008 => (21008, json!({"status": 1})),
            14100 => {
                claimed_observed = true;
                (14100, json!({"day": 13, "status": 2}))
            }
            23800 => {
                dispatch_reads += 1;
                let partner = if change_dispatch && dispatch_reads > 1 { 9 } else { 7 };
                (23800, json!({"free_times": 1, "coin_times": 0, "order_list": [{
                    "order_id": 37, "order_bid": 501, "status": 2, "end_time": now + 1800,
                    "assign_ids": [{"partner_id": partner}]
                }]}))
            }
            _ => panic!("unexpected caretaker reconciliation command {command}"),
        };
        stream.write_all(&reply(expected, value)).await.unwrap();
    }
    observed
}

#[tokio::test(flavor = "current_thread")]
async fn legacy_care_reward_reconciliation_reads_same_day_without_claiming() {
    let library = Library::new(Channel::Gjx);
    let before = std::fs::read(&library.path).unwrap();
    let at = chrono::DateTime::from_timestamp(i64::from(FREE_ALIAS_NOW) + 28800, 0).unwrap();
    let row = json!({"daily_day": at.format("%Y-%m-%d").to_string(),
        "daily_blocked": {"dailygift": "original unknown", "sign": "original unknown", "battlepass": "untouched"}});
    for cross_day in [false, true] {
        let (service, generation, peer) = free_alias_login_with_scenario(
            &library, FREE_ALIAS_NOW, FreeAliasScenario::LegacyCare { change_dispatch: false, cross_day },
        ).await;
        let result = service.investigate_legacy_care(generation, LegacyCareKind::Daily, row.clone(), None).await;
        service.disconnect().await;
        let observed = peer.await.unwrap();
        if cross_day {
            assert!(result.unwrap_err().contains("跨服务日"));
        } else {
            let result = result.unwrap();
            assert_eq!(result.resolved, ["dailygift", "sign"]);
            assert!(!result.release);
        }
        assert_eq!(observed.into_iter().filter(|cmd| !matches!(*cmd, 1197 | 1199)).collect::<Vec<_>>(),
            [10300, 21008, 14100]);
    }
    assert_eq!(std::fs::read(&library.path).unwrap(), before);
}

#[tokio::test(flavor = "current_thread")]
async fn legacy_care_dispatch_reconciliation_requires_stable_read_and_idle_source() {
    for (change_dispatch, idle_lock, should_release) in
        [(false, false, true), (true, false, false), (false, true, false)]
    {
        let library = Library::new(Channel::Gjx);
        let source = library._dir.path().join("legacy");
        let idle = source.join("idle_reward_receipts");
        std::fs::create_dir_all(&idle).unwrap();
        let digest = crate::legacy_giftcode::role_digest(7, "ns_300").unwrap();
        let lock = idle.join(format!("{digest}.lock"));
        if idle_lock {
            std::fs::write(&lock, b"original lock").unwrap();
        }
        let (service, generation, peer) = free_alias_login_with_scenario(
            &library, FREE_ALIAS_NOW, FreeAliasScenario::LegacyCare { change_dispatch, cross_day: false },
        ).await;
        let row = json!({"maintenance_state": "blocked", "maintenance_evidence": {"phases": [
            {"pendingDispatch": {"target": {"order_id": 37, "order_bid": 501},
                "partners": [7], "at": FREE_ALIAS_NOW - 1}}
        ]}});
        let result = service.investigate_legacy_care(generation, LegacyCareKind::Maintenance, row, Some(source)).await;
        service.disconnect().await;
        let observed = peer.await.unwrap();
        let result = result.unwrap();
        assert_eq!(result.release, should_release);
        assert!(result.resolved.is_empty());
        assert_eq!(observed.into_iter().filter(|cmd| !matches!(*cmd, 1197 | 1199)).collect::<Vec<_>>(),
            if idle_lock { vec![10300, 23800] } else { vec![10300, 23800, 23800] });
        if idle_lock {
            assert_eq!(std::fs::read(&lock).unwrap(), b"original lock");
        }
    }
}

async fn free_alias_login(library: &Library, now: u32)
    -> (LoginService,u64,tokio::task::JoinHandle<Vec<u16>>) {
    free_alias_login_with_scenario(library, now, FreeAliasScenario::Normal).await
}

async fn free_alias_login_with_scenario(library: &Library, now: u32, scenario: FreeAliasScenario)
    -> (LoginService,u64,tokio::task::JoinHandle<Vec<u16>>) {
    let listener=TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut stages=query_stages(listener.local_addr().unwrap(),&library.role,Channel::Gjx);
    // Entry policy, source preparation policy, original task policy.
    stages.extend([policy(),policy(),policy()]);
    let http=origin_staged::Transport::new(stages);
    let peer=free_alias_gateway_with_scenario(listener,library.role.clone(),now,scenario);
    let service=service(library,http);
    let(selected,_)=library.select();
    let snapshot=service.query_original_saved_roles(selected).await.unwrap();
    service.enter(snapshot.generation,library.role.rid,library.role.server_id.clone()).await.unwrap();
    (service,snapshot.generation,peer)
}

#[tokio::test(flavor = "current_thread")]
async fn local_workspace_runs_saved_sign_without_importing_legacy_data() {
    let library = Library::new(Channel::Gjx);
    let root = library._dir.path();
    let store = crate::settings::Store::new(root.join("settings-v1.protected"));
    let free = root.join("free-rewards-v1.sqlite3");
    let before = std::fs::read(&library.path).unwrap();
    let saved = store.create_local_workspace(None).unwrap();
    let source = store.legacy_source().unwrap().unwrap();
    assert!(!free.exists());
    assert!(!source.join("task_params.json").exists());
    let (service, generation, peer) = free_alias_login(&library, FREE_ALIAS_NOW).await;
    let admission = crate::tasks::ExecutionAdmission::load(&store, saved.revision.as_deref(), &free).unwrap();
    let result = service.run_prepared_tasks(vec!["sign".into()], generation, 7, "ns_300".into(), admission).await;
    service.disconnect().await;
    let observed = peer.await.unwrap();
    let batch = result.unwrap();
    assert_eq!(batch.results[0].kind, crate::free_rewards::Kind::Completed, "{:?}", batch.stop_reason);
    assert_eq!(batch.results[0].done, 1);
    assert_eq!(observed.iter().filter(|command| **command == 14101).count(), 1);
    let db = rusqlite::Connection::open(&free).unwrap();
    let confirmed: u64 = db.query_row(
        "SELECT COUNT(*) FROM free_reward_receipts WHERE task='sign' AND state='confirmed'",
        [], |row| row.get(0),
    ).unwrap();
    assert_eq!(confirmed, 1);
    assert_eq!(std::fs::read(&library.path).unwrap(), before);
    assert_eq!(store.snapshot().unwrap().revision, saved.revision);
    assert!(!source.join("task_params.json").exists());
}

async fn mail_workflow_boundary(drop_ack: bool, ordered_preset: bool) {
    use crate::free_rewards::Kind;
    use crate::login::service::ManualDailyPhase;

    let library = Library::new(Channel::Gjx);
    let root = library._dir.path();
    let settings = root.join("settings-v1.protected");
    let store = crate::settings::Store::new(settings.clone());
    let free = root.join("free-rewards-v1.sqlite3");
    let saved = store.create_local_workspace(None).unwrap();
    let saved = store.save_task(saved.revision.as_deref(), "mail", json!({"dry_run": false})).unwrap();
    let saved = store.save_task(saved.revision.as_deref(), "sign", json!({"dry_run": false})).unwrap();
    let settings_bytes = std::fs::read(&settings).unwrap();
    let account_bytes = std::fs::read(&library.path).unwrap();
    let scenario = if drop_ack { FreeAliasScenario::LostMailAck } else { FreeAliasScenario::Normal };
    let (service, generation, peer) = free_alias_login_with_scenario(&library, FREE_ALIAS_NOW, scenario).await;
    let admission = crate::tasks::ExecutionAdmission::load(&store, saved.revision.as_deref(), &free).unwrap();
    let mut keys = vec!["mail".to_owned(), "sign".to_owned()];
    let result = if ordered_preset {
        keys.push("mail".into());
        service.run_prepared_preset_after_preparation(
            keys.clone(), generation, 7, "ns_300".into(), admission, service.operation_revision(),
        ).await
    } else {
        service.run_prepared_tasks(keys.clone(), generation, 7, "ns_300".into(), admission.for_daily_dungeon_lobby()).await
    };
    service.disconnect().await;
    let observed = peer.await.unwrap();
    let batch = result.unwrap();
    assert_eq!(batch.results[0].task, "mail");
    assert_eq!(observed.iter().filter(|command| **command == 10802).count(), 1);
    assert!(batch.history_error.is_none(), "{:?}", batch.history_error);
    let history = crate::history::Store::new(&root.join("run-history-v1.sqlite3"))
        .list(&crate::history::Query { limit: 5, ..Default::default() }).unwrap();
    let record = &history.rows[0];
    assert_eq!(Some(&record.id), batch.history_id.as_ref());
    let db = rusqlite::Connection::open_with_flags(&free, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let states = db.prepare("SELECT task, state FROM free_reward_receipts ORDER BY rowid").unwrap()
        .query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))).unwrap()
        .collect::<rusqlite::Result<Vec<_>>>().unwrap();
    if drop_ack {
        assert_eq!(batch.results.len(), 1);
        assert_eq!(batch.results[0].kind, Kind::Pending, "{}", batch.results[0].detail);
        assert_eq!(batch.results[0].done, 0);
        assert_eq!(batch.remaining, keys);
        assert!(batch.stop_reason.as_deref().is_some_and(|reason| reason.contains("待核实")));
        assert!(!observed.iter().any(|command| matches!(*command, 14100 | 14101)));
        assert_eq!(record.remaining, keys);
        assert_eq!(record.results[0].kind, Kind::Pending);
        if !ordered_preset {
            assert_eq!(record.steps.last().unwrap().phase, ManualDailyPhase::Pending);
        }
        assert_eq!(record.verification.len(), 1);
        assert_eq!(record.verification[0].task, "mail");
        assert!(record.verification[0].write_result_unknown);
        assert_eq!(states, [("mail".to_owned(), "attempted".to_owned())]);
    } else {
        assert!(batch.remaining.is_empty(), "{:?}", batch.stop_reason);
        assert!(batch.stop_reason.is_none());
        assert_eq!(batch.results.iter().take(2).map(|row| (row.task, &row.kind, row.done)).collect::<Vec<_>>(),
            [("mail", &Kind::Completed, 1), ("sign", &Kind::Completed, 1)]);
        assert_eq!(batch.results.len(), keys.len());
        if ordered_preset {
            assert_eq!(batch.results[2].task, "mail");
            assert_eq!(batch.results[2].done, 0);
            assert_eq!(record.results[2].task, "mail");
        }
        assert_eq!(observed.iter().copied().filter(|command| matches!(*command, 10802 | 14101))
            .collect::<Vec<_>>(), [10802, 14101]);
        assert!(record.remaining.is_empty());
        assert!(record.verification.is_empty());
        assert_eq!(states, [("mail".to_owned(), "confirmed".to_owned()), ("sign".to_owned(), "confirmed".to_owned())]);
    }
    assert_eq!(std::fs::read(settings).unwrap(), settings_bytes);
    assert_eq!(std::fs::read(&library.path).unwrap(), account_bytes);
}

#[tokio::test]
async fn dungeon_lobby_mail_confirmation_advances_to_sign() {
    Box::pin(mail_workflow_boundary(false, false)).await;
}

#[tokio::test]
async fn dungeon_lobby_mail_unknown_keeps_current_and_unstarted_tail() {
    Box::pin(mail_workflow_boundary(true, false)).await;
}

#[tokio::test]
async fn ordered_preset_repeats_only_after_confirmed_first_pass() {
    for drop_ack in [false, true] {
        Box::pin(mail_workflow_boundary(drop_ack, true)).await;
    }
}

#[tokio::test]
async fn dungeon_lobby_orderact_keeps_confirmed_task_when_level_ack_is_lost() {
    use crate::free_rewards::Kind;

    for drop_level_ack in [false, true] {
        let library = Library::new(Channel::Gjx);
        let root = library._dir.path();
        let settings_path = root.join("settings-v1.protected");
        let store = crate::settings::Store::new(settings_path.clone());
        let saved = store.create_local_workspace(None).unwrap();
        let saved = store.save_task(saved.revision.as_deref(), "orderact",
            json!({"claim": true, "submit_tasks": true, "max_claim": 2, "dry_run": false})).unwrap();
        let source = store.legacy_source().unwrap().unwrap();
        let lock = source.join("unattended.lock");
        let kept_paths = [&settings_path, &library.path, &lock];
        let kept = kept_paths.map(|path| std::fs::read(path).unwrap());
        let free = root.join("free-rewards-v1.sqlite3");
        let admission = crate::tasks::ExecutionAdmission::load(&store, saved.revision.as_deref(), &free)
            .unwrap().for_daily_dungeon_lobby();
        let keys = ["orderact", "sign"].map(str::to_owned).to_vec();
        let (service, generation, peer) = free_alias_login_with_scenario(
            &library, FREE_ALIAS_NOW, FreeAliasScenario::Orderact { drop_level_ack },
        ).await;
        let result = service.run_prepared_tasks(keys.clone(), generation, 7, "ns_300".into(), admission).await;
        service.disconnect().await;
        let observed = peer.await.unwrap();
        let batch = result.unwrap();
        assert!(batch.history_error.is_none(), "{:?}", batch.history_error);

        let history = crate::history::Store::new(&root.join("run-history-v1.sqlite3"))
            .list(&crate::history::Query { limit: 5, ..Default::default() }).unwrap();
        assert_eq!(history.rows.len(), 1);
        let row = &history.rows[0];
        assert_eq!(Some(&row.id), batch.history_id.as_ref());
        assert_eq!(row.remaining, batch.remaining);
        let received = batch.results.iter().map(|entry| (entry.task, &entry.kind, entry.done)).collect::<Vec<_>>();
        let sent = observed.iter().copied().filter(|command| matches!(*command, 28702 | 28704 | 14101))
            .collect::<Vec<_>>();
        let db = rusqlite::Connection::open_with_flags(&free, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        let states = db.prepare("SELECT task, state FROM free_reward_receipts ORDER BY rowid").unwrap()
            .query_map([], |record| Ok((record.get::<_, String>(0)?, record.get::<_, String>(1)?))).unwrap()
            .collect::<rusqlite::Result<Vec<_>>>().unwrap();
        let states = states.iter().map(|(task, state)| (task.as_str(), state.as_str())).collect::<Vec<_>>();
        if drop_level_ack {
            assert_eq!(received, [("orderact", &Kind::Pending, 1)], "{:?}", batch.results);
            assert_eq!(batch.remaining, keys);
            assert!(!observed.iter().any(|command| matches!(*command, 14100 | 14101)));
            assert_eq!(sent, [28702, 28704]);
            assert_eq!(states, [("orderact", "confirmed"), ("orderact", "attempted")]);
            assert_eq!(row.results[0].kind, Kind::Pending);
            assert_eq!(row.results[0].done, 1);
            assert_eq!(row.verification.len(), 1);
            assert_eq!(row.verification[0].task, "orderact");
            assert!(row.verification[0].write_result_unknown);
        } else {
            assert_eq!(received, [("orderact", &Kind::Completed, 2), ("sign", &Kind::Completed, 1)], "{:?}", batch.results);
            assert!(batch.remaining.is_empty() && batch.stop_reason.is_none());
            assert_eq!(sent, [28702, 28704, 14101]);
            assert_eq!(states, [("orderact", "confirmed"), ("orderact", "confirmed"), ("sign", "confirmed")]);
            assert!(row.verification.is_empty());
        }
        assert_eq!(kept_paths.map(|path| std::fs::read(path).unwrap()), kept);
        assert!(!source.join("task_params.json").exists());
    }
}

#[tokio::test]
async fn dungeon_lobby_local_workspace_confirms_all_five_resource_tasks_in_order() {
    use crate::free_rewards::Kind;

    let library = Library::new(Channel::Gjx);
    let root = library._dir.path();
    let settings_path = root.join("settings-v1.protected");
    let store = crate::settings::Store::new(settings_path.clone());
    let free = root.join("free-rewards-v1.sqlite3");
    let mut saved = store.create_local_workspace(None).unwrap();
    let keys = ["hangji", "mail", "sign", "goldtouch", "friendenergy"];
    for (key, options) in lobby_resource_options() {
        saved = store.save_task(saved.revision.as_deref(), key, options).unwrap();
    }
    let source = store.legacy_source().unwrap().unwrap();
    let owner_lock_path = source.join("unattended.lock");
    let owner_lock = std::fs::read(&owner_lock_path).unwrap();
    let settings = std::fs::read(&settings_path).unwrap();
    let accounts = std::fs::read(&library.path).unwrap();
    let (service, generation, peer) = free_alias_login_with_scenario(
        &library, FREE_ALIAS_NOW, FreeAliasScenario::ResourceTail,
    ).await;
    let admission = crate::tasks::ExecutionAdmission::load(&store, saved.revision.as_deref(), &free)
        .unwrap().for_daily_dungeon_lobby();
    let result = service.run_prepared_tasks(keys.map(str::to_owned).to_vec(), generation, 7, "ns_300".into(), admission).await;
    service.disconnect().await;
    let observed = peer.await.unwrap();
    let batch = result.unwrap();
    assert!(batch.remaining.is_empty() && batch.stop_reason.is_none(), "{:?}", batch.stop_reason);
    assert!(batch.history_error.is_none(), "{:?}", batch.history_error);
    assert_eq!(batch.results.iter().map(|row| (row.task, &row.kind, row.done)).collect::<Vec<_>>(),
        keys.map(|key| (key, &Kind::Completed, 1)));
    assert_eq!(observed.into_iter().filter(|command|
        matches!(*command, 13018 | 10802 | 14101 | 23607 | 13317 | 13334)).collect::<Vec<_>>(),
        [13018, 10802, 14101, 23607, 13334]);

    let db = rusqlite::Connection::open_with_flags(&free, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let states = db.prepare("SELECT task, state FROM free_reward_receipts ORDER BY rowid").unwrap()
        .query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))).unwrap()
        .collect::<rusqlite::Result<Vec<_>>>().unwrap();
    assert_eq!(states, keys.map(|key| (key.to_owned(), "confirmed".to_owned())));
    let history = crate::history::Store::new(&root.join("run-history-v1.sqlite3"))
        .list(&crate::history::Query { limit: 5, ..Default::default() }).unwrap();
    assert_eq!(history.rows.len(), 1);
    let record = &history.rows[0];
    assert_eq!(Some(&record.id), batch.history_id.as_ref());
    assert!(record.remaining.is_empty() && record.verification.is_empty());
    assert_eq!(record.results.iter().map(|row| (row.task.as_str(), &row.kind, row.done)).collect::<Vec<_>>(),
        keys.map(|key| (key, &Kind::Completed, 1)));
    assert_eq!(std::fs::read(settings_path).unwrap(), settings);
    assert_eq!(std::fs::read(&library.path).unwrap(), accounts);
    assert_eq!(std::fs::read(owner_lock_path).unwrap(), owner_lock);
    assert!(!source.join("task_params.json").exists());
}

#[tokio::test]
async fn dungeon_lobby_idle_uses_the_original_saved_intelligence_headroom() {
    use crate::free_rewards::Kind;

    for (headroom, expected) in [
        (None, Some(Kind::Deferred)),
        (Some(json!(0)), Some(Kind::Completed)),
        (Some(Value::Null), Some(Kind::Completed)),
        (Some(json!(100_001)), None),
    ] {
        let library = Library::new(Channel::Gjx);
        let root = library._dir.path();
        let source = root.join("old-idle-settings");
        std::fs::create_dir(&source).unwrap();
        let mut params = json!({"hangji":{"dry_run":false}});
        if let Some(value) = headroom.as_ref() {
            params["hangji"]["idle_headroom"] = value.clone();
        }
        let raw = serde_json::to_vec(&params).unwrap();
        let task_file = source.join("task_params.json");
        std::fs::write(&task_file, &raw).unwrap();
        std::fs::write(source.join("unattended.lock"), b"").unwrap();
        let store = crate::settings::Store::new(root.join("idle-settings.protected"));
        let saved = store.import_folder(None, &source).unwrap();
        let free = root.join("free-rewards-v1.sqlite3");
        let admission = crate::tasks::ExecutionAdmission::load(&store, saved.revision.as_deref(), &free)
            .unwrap().for_daily_dungeon_lobby();
        let (service, generation, peer) = free_alias_login(&library, FREE_ALIAS_NOW).await;
        let batch = service.run_prepared_tasks(
            vec!["hangji".into(), "sign".into()], generation, 7, "ns_300".into(), admission,
        ).await;
        service.disconnect().await;
        let observed = peer.await.unwrap();
        if let Some(expected) = expected {
            let batch = batch.unwrap();
            let claimed = expected == Kind::Completed;
            let idle = &batch.results[0];
            assert_eq!(idle.task, "hangji");
            assert_eq!(idle.kind, expected, "{}", idle.detail);
            assert_eq!(idle.done, usize::from(claimed));
            assert_eq!(batch.results[1].task, "sign");
            assert_eq!(batch.results[1].kind, Kind::Completed);
            assert!(batch.remaining.is_empty());
            assert_eq!(observed.iter().filter(|command| **command == 13018).count(), usize::from(claimed));
            if claimed {
                let db = rusqlite::Connection::open_with_flags(&free, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
                let before: String = db.query_row(
                    "SELECT before_json FROM free_reward_receipts WHERE task='hangji' AND state='confirmed'",
                    [], |row| row.get(0),
                ).unwrap();
                let before: Value = serde_json::from_str(&before).unwrap();
                assert_eq!(before["deferIntelligence"], headroom != Some(Value::Null));
                assert_eq!(before["intelligenceHeadroom"], 0);
            } else {
                assert!(idle.evidence.iter().any(|row| row["deferred"] == true && row["headroom"] == 2000));
            }
        } else {
            assert!(batch.unwrap_err().contains("0至100000"));
            assert!(!observed.iter().any(|command| matches!(*command, 13017 | 13018 | 14100 | 14101)));
        }
        assert_eq!(std::fs::read(task_file).unwrap(), raw);
        assert_eq!(store.snapshot().unwrap().revision, saved.revision);
    }
}

#[tokio::test(flavor="current_thread")]
async fn saved_free_alias_original_present_pending_blocks_restart_next_day_but_other_rid_runs() {
    let mut library=Library::new(Channel::Gjx);
    add_free_alias(&library,FREE_ALIAS_ACCOUNT,&library.role,false);
    let independent=Role{rid:9,name:"independent saved role".into(),..library.role.clone()};
    let independent_id=add_free_alias(&library,"login30-independent",&independent,true);
    let(source,state,lock)=free_alias_source(&library,true);
    let original=free_alias_execution(&library,&source);
    let path=library._dir.path().join("free-rewards-v1.sqlite3");
    let settings=std::fs::read(library._dir.path().join("free-settings.protected")).unwrap();
    for now in [FREE_ALIAS_NOW,FREE_ALIAS_NOW+86400] {
        let(service,generation,peer)=free_alias_login(&library,now).await;
        // Reopen the protected saved settings after the first original Context
        // and socket have gone, retaining the old unknown rather than a new DB.
        let admission=if now==FREE_ALIAS_NOW {original.clone()}else{
            let store=crate::settings::Store::new(library._dir.path().join("free-settings.protected"));
            let saved=store.snapshot().unwrap();
            crate::tasks::ExecutionAdmission::load(&store,saved.revision.as_deref(),&path).unwrap()
        };
        let error=service.run_prepared_tasks(vec!["sign".into()],generation,7,"ns_300".into(),admission).await.unwrap_err();
        assert!(error.contains("旧版有未确认"),"{error}");
        service.disconnect().await;
        assert!(peer.await.unwrap().is_empty(),"alias pending must stop before any reward wire");
        assert!(!path.exists(),"old unknown cannot be imported as an empty free journal");
        assert_eq!(std::fs::read(source.join("unattended.json")).unwrap(),state);
        assert_eq!(std::fs::read(source.join("unattended.lock")).unwrap(),lock);
        assert_eq!(std::fs::read(library._dir.path().join("free-settings.protected")).unwrap(),settings);
    }
    library.id=independent_id; library.role=independent;
    let(service,generation,peer)=free_alias_login(&library,FREE_ALIAS_NOW+86400).await;
    let batch=service.run_prepared_tasks(vec!["sign".into()],generation,9,"ns_300".into(),original).await.unwrap();
    service.disconnect().await;
    assert_eq!(batch.results[0].kind,crate::free_rewards::Kind::Completed,"{:?}",batch.stop_reason);
    assert_eq!(batch.results[0].done,1);
    assert_eq!(peer.await.unwrap().iter().filter(|command|**command==14101).count(),1);
    assert_eq!(std::fs::read(source.join("unattended.json")).unwrap(),state);
    assert_eq!(std::fs::read(source.join("unattended.lock")).unwrap(),lock);
}

#[tokio::test(flavor="current_thread")]
async fn saved_free_alias_rechecks_original_caretaker_at_actual_sql_send_boundary() {
    let library=Library::new(Channel::Gjx);
    add_free_alias(&library,FREE_ALIAS_ACCOUNT,&library.role,false);
    let(source,_,lock)=free_alias_source(&library,false);
    let original=free_alias_execution(&library,&source);
    let(service,generation,peer)=free_alias_login(&library,FREE_ALIAS_NOW).await;
    let changed=source.join("unattended.json");
    let hit=std::rc::Rc::new(std::cell::Cell::new(false));let injected=hit.clone();
    crate::receipts::ordinary::set_test_hook("ordinary-before-sql",Box::new(move |_|{
        injected.set(true);
        let identity=crate::spending::identity(FREE_ALIAS_ACCOUNT,"gjx",7,"ns_300").unwrap();
        std::fs::write(&changed,serde_json::to_vec(&json!({"schema":1,"enabled":false,"roles":{
            identity:{"daily_state":"reserved","reason":"changed after original alias capture"}
        }})).unwrap()).unwrap();
    }));
    let batch=service.run_prepared_tasks(vec!["sign".into()],generation,7,"ns_300".into(),original).await.unwrap();
    service.disconnect().await;
    assert!(hit.get(),"the real OrdinaryWriteOwner SQL boundary must be reached");
    assert_eq!(batch.results[0].kind,crate::free_rewards::Kind::Failed);
    assert!(peer.await.unwrap().iter().all(|command|[1199,14100].contains(command)));
    assert_eq!(std::fs::read(source.join("unattended.lock")).unwrap(),lock);
    let db=rusqlite::Connection::open(library._dir.path().join("free-rewards-v1.sqlite3")).unwrap();
    let rows:Vec<(String,String)>=db.prepare("SELECT state,after_json FROM free_reward_receipts WHERE task='sign'").unwrap()
        .query_map([],|row|Ok((row.get(0)?,row.get(1)?))).unwrap().collect::<rusqlite::Result<_>>().unwrap();
    assert_eq!(rows.len(),1);assert_eq!(rows[0].0,"not_sent");
    assert!(rows[0].1.contains("transport-confirmed-not-sent"));
}

#[tokio::test(flavor="current_thread")]
async fn saved_free_alias_dry_sign_does_not_acquire_original_caretaker_lock() {
    use fs2::FileExt;
    let library=Library::new(Channel::Gjx);
    add_free_alias(&library,FREE_ALIAS_ACCOUNT,&library.role,false);
    let(source,state,lock)=free_alias_source(&library,true);
    let held=std::fs::OpenOptions::new().read(true).write(true).open(source.join("unattended.lock")).unwrap();
    held.try_lock_exclusive().unwrap();
    let(service,generation,peer)=free_alias_login(&library,FREE_ALIAS_NOW).await;
    let admission=crate::tasks::Admission{journal_path:library._dir.path().join("free-rewards-v1.sqlite3"),
        legacy_source:Some(source.clone()),params:std::collections::BTreeMap::from([("sign".into(),json!({"dry_run":true}))])};
    let batch=service.run_tasks(vec!["sign".into()],generation,7,"ns_300".into(),admission).await.unwrap();
    service.disconnect().await;
    assert_eq!(batch.results[0].kind,crate::free_rewards::Kind::Queried,"{:?}",batch.stop_reason);
    let wire=peer.await.unwrap();assert!(wire.contains(&14100));assert!(!wire.contains(&14101));
    assert!(!library._dir.path().join("free-rewards-v1.sqlite3").exists());
    // Keep the writer lock through the complete public query and disconnect;
    // release it before Windows byte-locking permits an independent byte read.
    drop(held);
    assert_eq!(std::fs::read(source.join("unattended.json")).unwrap(),state);
    assert_eq!(std::fs::read(source.join("unattended.lock")).unwrap(),lock);
}

#[tokio::test(flavor="current_thread")]
async fn saved_free_alias_giftcode_keeps_typed_role_digest_distinct_from_saved_account_identity() {
    let library=Library::new(Channel::Gjx);
    add_free_alias(&library,FREE_ALIAS_ACCOUNT,&library.role,false);
    let(source,state,lock)=free_alias_source(&library,false);
    let original=free_alias_execution(&library,&source);
    let options=crate::giftcode_sources::Options::from_saved(&original.reward_admission().params["giftcode"]).unwrap();
    let count=crate::giftcode_sources::load_plan(&source,&options).unwrap().codes().len();
    let account_identity=crate::spending::identity(ACCOUNT,"gjx",7,"ns_300").unwrap();
    let digest=crate::legacy_giftcode::role_digest(7,"ns_300").unwrap();assert_ne!(digest,account_identity);
    let(service,generation,peer)=free_alias_login(&library,FREE_ALIAS_NOW).await;
    let batch=service.run_prepared_tasks(vec!["giftcode".into()],generation,7,"ns_300".into(),original).await.unwrap();
    service.disconnect().await;
    assert_ne!(batch.results[0].kind,crate::free_rewards::Kind::Failed,"{:?}",batch.stop_reason);
    assert_eq!(peer.await.unwrap().iter().filter(|command|**command==10945).count(),count);
    let db=rusqlite::Connection::open(library._dir.path().join("free-rewards-v1.sqlite3")).unwrap();
    let confirmed:u64=db.query_row("SELECT COUNT(*) FROM free_reward_receipts WHERE task='giftcode' AND identity=? AND state='confirmed'",[digest],|row|row.get(0)).unwrap();
    assert_eq!(confirmed as usize,count);
    assert_eq!(std::fs::read(source.join("unattended.json")).unwrap(),state);
    assert_eq!(std::fs::read(source.join("unattended.lock")).unwrap(),lock);
}


#[tokio::test(flavor="current_thread")]
async fn scheduler_public_controller_native_batch_sign_and_persistent_alias_unknown_are_one_original_path(){
    use crate::scheduler::{Controller as Scheduler,Edit,Store as Plans,Target};
    let mut library=Library::new(Channel::Gjx);
    let alias=add_free_alias(&library,"scheduler-native-alias",&library.role,true);
    let independent=Role{rid:9,name:"scheduler independent".into(),..library.role.clone()};
    let independent_id=add_free_alias(&library,"scheduler-independent",&independent,true);
    let(source,original_state,original_lock)=free_alias_source(&library,false);
    let settings=crate::settings::Store::new(library._dir.path().join("settings-v1.protected"));settings.import_folder(None,&source).unwrap();
    let plans=Plans::new(library._dir.path().join("scheduler-v1.json"));
    let profile=Edit{id:None,name:"Original free schedule".into(),enabled:true,mode:"interval".into(),time:"08:00".into(),interval_min:1,days:vec![0,1,2,3,4,5,6],tasks:vec!["sign".into()],account_ids:vec![library.id.clone()],timezone_offset_seconds:28800,catch_up:true};
    let saved=plans.save(None,profile.clone(),FREE_ALIAS_NOW as i64).unwrap();let first=saved.rows[0].id.clone();
    let native=Scheduler::default();native.initialize(library._dir.path().into(),library.leases.clone()).unwrap();
    let listener=TcpListener::bind("127.0.0.1:0").await.unwrap();let mut stages=query_stages(listener.local_addr().unwrap(),&library.role,Channel::Gjx);stages.extend([policy(),policy(),policy()]);
    let http=origin_staged::Transport::new(stages);let peer=free_alias_gateway(listener,library.role.clone(),FREE_ALIAS_NOW);
    native.test_batch(crate::batch::Controller::scheduler_native_service_fixture(service(&library,http)));
    native.tick_at(FREE_ALIAS_NOW as i64,Some(&first),true).await.unwrap();
    tokio::time::timeout(Duration::from_secs(15),async{
        loop{let view=native.snapshot().await.unwrap();if !view.active{assert_eq!(view.profiles.rows[0].dispatch_state,"started");assert_eq!(view.profiles.rows[0].run_count,1);break;}tokio::time::sleep(Duration::from_millis(20)).await;}
    }).await.unwrap();
    assert_eq!(peer.await.unwrap().iter().filter(|command|**command==14101).count(),1);
    let saved=plans.snapshot(FREE_ALIAS_NOW as i64).unwrap();
    let held=plans.reserve(saved.revision.as_deref(),&first,vec![Target{account_id:library.id.clone(),rid:7,server_id:"ns_300".into()}],FREE_ALIAS_NOW as i64,true).unwrap();
    // Simulate process termination AFTER durable dispatch reservation, without
    // claiming a sender outcome. A new saved alias and next day grant no replay.
    drop(held);let saved=plans.snapshot(FREE_ALIAS_NOW as i64+86400).unwrap();let mut second=profile.clone();second.account_ids=vec![alias];second.name="Alias must remain fenced".into();let saved=plans.save(saved.revision.as_deref(),second,FREE_ALIAS_NOW as i64+86400).unwrap();let blocked=saved.rows[1].id.clone();
    let restarted=Scheduler::default();restarted.initialize(library._dir.path().into(),library.leases.clone()).unwrap();
    let error=restarted.tick_at(FREE_ALIAS_NOW as i64+86400,Some(&blocked),true).await.unwrap_err();assert!(error.contains("同一角色"),"{error}");assert_eq!(plans.snapshot(FREE_ALIAS_NOW as i64+86400).unwrap().rows[0].dispatch_state,"reserved");
    let saved=plans.snapshot(FREE_ALIAS_NOW as i64+86400).unwrap();let mut other=profile;other.account_ids=vec![independent_id.clone()];other.name="Other RID proceeds".into();let saved=plans.save(saved.revision.as_deref(),other,FREE_ALIAS_NOW as i64+86400).unwrap();let other_id=saved.rows[2].id.clone();
    library.id=independent_id;library.role=independent;
    let listener=TcpListener::bind("127.0.0.1:0").await.unwrap();let mut stages=query_stages(listener.local_addr().unwrap(),&library.role,Channel::Gjx);stages.extend([policy(),policy(),policy()]);let peer=free_alias_gateway(listener,library.role.clone(),FREE_ALIAS_NOW+86400);
    restarted.test_batch(crate::batch::Controller::scheduler_native_service_fixture(service(&library,origin_staged::Transport::new(stages))));
    restarted.tick_at(FREE_ALIAS_NOW as i64+86400,Some(&other_id),true).await.unwrap();
    tokio::time::timeout(Duration::from_secs(15),async{loop{let view=restarted.snapshot().await.unwrap();if !view.active{assert_eq!(view.profiles.rows[2].dispatch_state,"started");break;}tokio::time::sleep(Duration::from_millis(20)).await;}}).await.unwrap();
    assert_eq!(peer.await.unwrap().iter().filter(|command|**command==14101).count(),1);
    assert_eq!(std::fs::read(source.join("unattended.json")).unwrap(),original_state);assert_eq!(std::fs::read(source.join("unattended.lock")).unwrap(),original_lock);
    let db=rusqlite::Connection::open(library._dir.path().join("free-rewards-v1.sqlite3")).unwrap();let count:u64=db.query_row("SELECT COUNT(*) FROM free_reward_receipts WHERE task='sign' AND state='confirmed'",[],|row|row.get(0)).unwrap();assert_eq!(count,2);
}


#[tokio::test(flavor="current_thread")]
async fn scheduler_public_native_batch_online_not_ready_remains_a_future_interval_without_any_mutation(){
 use crate::scheduler::{Controller as Scheduler,Edit,Store as Plans};
 let library=Library::new(Channel::Gjx);let(source,state,lock)=free_alias_source(&library,false);let settings=crate::settings::Store::new(library._dir.path().join("settings-v1.protected"));settings.import_folder(None,&source).unwrap();
 let plans=Plans::new(library._dir.path().join("scheduler-v1.json"));let saved=plans.save(None,Edit{id:None,name:"Online interval".into(),enabled:true,mode:"interval".into(),time:"08:00".into(),interval_min:1,days:vec![0,1,2,3,4,5,6],tasks:vec!["online".into()],account_ids:vec![library.id.clone()],timezone_offset_seconds:28800,catch_up:false},FREE_ALIAS_NOW as i64).unwrap();let id=saved.rows[0].id.clone();
 let listener=TcpListener::bind("127.0.0.1:0").await.unwrap();let mut stages=query_stages(listener.local_addr().unwrap(),&library.role,Channel::Gjx);stages.extend([policy(),policy(),policy()]);let peer=free_alias_gateway(listener,library.role.clone(),FREE_ALIAS_NOW);
 let native=Scheduler::default();native.initialize(library._dir.path().into(),library.leases.clone()).unwrap();native.test_batch(crate::batch::Controller::scheduler_native_service_fixture(service(&library,origin_staged::Transport::new(stages))));native.tick_at(FREE_ALIAS_NOW as i64,Some(&id),true).await.unwrap();
 tokio::time::timeout(Duration::from_secs(15),async{loop{let view=native.snapshot().await.unwrap();if !view.active{assert_eq!(view.profiles.rows[0].dispatch_state,"started");assert_eq!(view.profiles.rows[0].last_result,"completed");break;}tokio::time::sleep(Duration::from_millis(20)).await;}}).await.unwrap();
 let wire=peer.await.unwrap();assert!(wire.contains(&10926));assert!(wire.iter().all(|command|[1199,10926].contains(command)));assert!(plans.snapshot(FREE_ALIAS_NOW as i64+60).unwrap().rows[0].due);assert_eq!(std::fs::read(source.join("unattended.json")).unwrap(),state);assert_eq!(std::fs::read(source.join("unattended.lock")).unwrap(),lock);
}
