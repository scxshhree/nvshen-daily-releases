use super::*;
use crate::{
    accounts::{AccountGuard, NewAccount, SelectedLogin, Store as Accounts},
    codec::{encode_fields, frame, Codec},
    dispatch_plan::Entry,
    economic_callers::dispatch_plan::receipts::fixture::{imported, Input},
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

const PASSWORD: &str = "care32-connect-original-private-password";
const POLICY: &str =
    "https://github.com/scxshhree/nvshen-daily-releases/releases/latest/download/update-policy.json";
const LICENSE: &str = "https://docs.qq.com/dop-api/opendoc";
const WAIT: Duration = Duration::from_secs(15);

struct Fixture {
    input: Input,
    accounts: Accounts,
    id: String,
    guard: AccountGuard,
    selected: Option<SelectedLogin>,
    prepared: PreparedRead,
    channel: Channel,
}

impl Fixture {
    fn new(channel: Channel) -> Self {
        let input = imported(json!({"max_orders":1}), Entry::Maintenance);
        let accounts = Accounts::new(input.destination.path().join("connect-accounts.protected"));
        let saved = accounts
            .add(
                None,
                NewAccount {
                    account: "account".into(),
                    password: Zeroizing::new(PASSWORD.into()),
                    channel,
                    note: "care32 original probe selection".into(),
                    enabled: true,
                    binding: Some(input.saved.role().into()),
                },
            )
            .unwrap();
        let id = saved.accounts[0].id.clone();
        let selected = accounts
            .select_batch(saved.revision.as_deref(), std::slice::from_ref(&id))
            .unwrap();
        let guard = selected.guard_for(&id).unwrap().unwrap();
        let prepared = input
            .execution
            .preflight_dispatch_read(
                "account",
                channel.id(),
                input.saved.role(),
                Entry::Maintenance,
            )
            .unwrap()
            .bind_account_guard(Some(guard.clone()))
            .unwrap();
        let (_, selected) = selected.into_iter().next().unwrap();
        Self {
            input,
            accounts,
            id,
            guard,
            selected: Some(selected),
            prepared,
            channel,
        }
    }

    fn service(&self, http: origin_staged::Transport) -> Arc<LoginService> {
        let mut service =
            LoginService::with_lease_root(self.input.destination.path().join("connect-leases"))
                .unwrap();
        service.client = AuthClient::with_origin_staged(http).unwrap();
        Arc::new(service)
    }

    fn run(
        &mut self,
        service: &Arc<LoginService>,
        cancel: CancellationToken,
    ) -> tokio::task::JoinHandle<Result<Snapshot, String>> {
        let selected = self.selected.take().unwrap();
        let prepared = self.prepared.clone();
        let original = self.input.execution.clone();
        let service = service.clone();
        tokio::spawn(async move {
            service
                .connect_caretaker_selected(selected, original, prepared, cancel)
                .await
        })
    }

    fn edit_settings(&self) {
        let store =
            crate::settings::Store::new(self.input.destination.path().join("settings.protected"));
        let saved = store.snapshot().unwrap();
        store
            .save_task(
                saved.revision.as_deref(),
                "dispatch",
                json!({"max_orders":2}),
            )
            .unwrap();
        assert!(self.prepared.check_new_work().is_err());
        self.guard.recheck().unwrap();
    }

    async fn check_closed(&self, service: &LoginService) {
        assert!(service.context.lock().await.is_none());
        assert!(service.operation.lock().unwrap().is_none());
        let snapshot = service.snapshot().await;
        assert!(!snapshot.connected);
        let raw = serde_json::to_string(&snapshot).unwrap();
        for secret in [PASSWORD, "care32-code", "care32-token", "dpapi-user-v1"] {
            assert!(!raw.contains(secret), "{secret}");
        }
        assert!(!self
            .input
            .destination
            .path()
            .join("caretaker-events.sqlite3")
            .exists());
        self.guard.recheck().unwrap();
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

fn stages(address: SocketAddr, fixture: &Fixture) -> Vec<Stage> {
    let role = fixture.input.saved.role();
    let mut stages = vec![
        policy(),
        stage(
            Method::GET,
            LICENSE,
            json!({
                "enabled":true, "allow":[[role.rid, role.server_id]],
                "deny":[], "expire":"", "unknown_policy":"reject", "deny_policy":"reject"
            })
            .to_string(),
        ),
    ];
    if fixture.channel == Channel::H365 {
        stages.extend([
            stage(
                Method::POST,
                "https://api.zuczxt.cn/api/v1/user/login",
                json!({"data":"care32-token"}).to_string(),
            ),
            stage(
                Method::GET,
                "https://api.zuczxt.cn/api/v1/user/get-user-info",
                json!({"code":0,"data":{"uuid":"42"}}).to_string(),
            ),
        ]);
    } else {
        stages.push(stage(
            Method::POST,
            "https://tcgap.nszsapi.top/api/user/login",
            json!({
                "result":true,
                "data":crate::login::auth::encrypt(
                    &json!({"user_id":42,"code":"care32-code","token":"care32-token"}).to_string()
                )
            })
            .to_string(),
        ));
    }
    stages.extend([
        stage(
            Method::GET,
            "http://api.ybwk.xyz/api.php/local/local/cdn/",
            "{cdn3='care32-connect-salt'}".into(),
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
    stages
}

async fn wire(stream: &mut TcpStream) -> Option<u16> {
    tokio::time::timeout(WAIT, async {
        let size = match stream.read_u32().await {
            Ok(size) => size,
            Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => return None,
            Err(error) => panic!("Caretaker login loopback read failed: {error}"),
        };
        assert!((2..=4 * 1024 * 1024).contains(&size));
        let command = stream.read_u16().await.unwrap();
        let mut body = vec![0; size as usize - 2];
        stream.read_exact(&mut body).await.unwrap();
        Some(command)
    })
    .await
    .expect("The original caretaker login connection did not close")
}

fn reply(command: u16, value: Value) -> Vec<u8> {
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    frame(
        command,
        &encode_fields(&codec.schema.recv[&command.to_string()], &value, 0).unwrap(),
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
        tokio::time::timeout(WAIT, self.reached.acquire())
            .await
            .unwrap()
            .unwrap()
            .forget();
    }
    fn release(&self) {
        self.released.add_permits(1);
    }
    async fn block(&self) {
        self.reached.add_permits(1);
        tokio::time::timeout(WAIT, self.released.acquire())
            .await
            .unwrap()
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

fn peer(
    listener: TcpListener,
    role: Role,
    enter: bool,
    pause: Option<(usize, u16, Arc<WirePause>)>,
) -> tokio::task::JoinHandle<Vec<Vec<u16>>> {
    tokio::spawn(async move {
        let mut observed = Vec::new();
        for connection in 0..if enter { 2 } else { 1 } {
            let (mut stream, _) = tokio::time::timeout(WAIT, listener.accept())
                .await
                .unwrap()
                .unwrap();
            let mut preamble = vec![0; crate::transport::PREAMBLE.len()];
            stream.read_exact(&mut preamble).await.unwrap();
            assert_eq!(preamble, crate::transport::PREAMBLE);
            assert_eq!(wire(&mut stream).await, Some(1197));
            assert_eq!(wire(&mut stream).await, Some(1110));
            let mut commands = vec![1197, 1110];
            pause_at(&pause, connection, 1110).await;
            stream.write_all(&reply(1110, json!({
                "code":1, "roles":[{
                    "rid":role.rid, "srv_id":role.server_id, "name":role.name, "lev":role.level
                }]
            }))).await.unwrap();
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
                .write_all(&reply(
                    10102,
                    json!({
                        "code":1, "timestamp":1794268800u64
                    }),
                ))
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

#[tokio::test]
async fn care32_connect_each_policy_auth_directory_wait_rejects_saved_settings_edit() {
    for channel in [Channel::Gjx, Channel::H365] {
        let count = if channel == Channel::H365 { 7 } else { 6 };
        for changed_at in 0..count {
            let mut fixture = Fixture::new(channel);
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let mut stages = stages(listener.local_addr().unwrap(), &fixture);
            assert_eq!(stages.len(), count);
            let pause = Pause::new();
            stages[changed_at].pause = Some(pause.clone());
            let http = origin_staged::Transport::new(stages);
            let service = fixture.service(http.clone());
            let run = fixture.run(&service, CancellationToken::new());
            pause.wait().await;
            fixture.edit_settings();
            pause.release();
            assert!(run.await.unwrap().is_err(), "{channel:?}/{changed_at}");
            assert_eq!(http.completed().1.len(), changed_at + 1);
            fixture.check_closed(&service).await;
            assert!(
                tokio::time::timeout(Duration::from_millis(30), listener.accept())
                    .await
                    .is_err()
            );
        }
    }
}

#[tokio::test]
async fn care32_connect_entry_policy_edit_preserves_original_query_but_never_opens_entry() {
    let mut fixture = Fixture::new(Channel::Gjx);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut stages = stages(listener.local_addr().unwrap(), &fixture);
    let pause = Pause::new();
    let mut entry_policy = policy();
    entry_policy.pause = Some(pause.clone());
    stages.push(entry_policy);
    let http = origin_staged::Transport::new(stages);
    let peer = peer(listener, fixture.input.saved.role().clone(), false, None);
    let service = fixture.service(http.clone());
    let run = fixture.run(&service, CancellationToken::new());
    pause.wait().await;
    fixture.edit_settings();
    pause.release();
    assert!(run.await.unwrap().is_err());
    assert_eq!(http.completed().0, 0);
    fixture.check_closed(&service).await;
    assert_eq!(peer.await.unwrap(), vec![vec![1197, 1110]]);
}

#[tokio::test]
async fn care32_connect_discovery_wait_stops_before_any_entry_and_closes_original_socket() {
    let mut fixture = Fixture::new(Channel::Gjx);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let http = origin_staged::Transport::new(stages(listener.local_addr().unwrap(), &fixture));
    let pause = WirePause::new();
    let peer = peer(
        listener,
        fixture.input.saved.role().clone(),
        false,
        Some((0, 1110, pause.clone())),
    );
    let service = fixture.service(http.clone());
    let run = fixture.run(&service, CancellationToken::new());
    pause.wait().await;
    fixture.edit_settings();
    pause.release();
    assert!(run.await.unwrap().is_err());
    assert_eq!(http.completed().0, 0);
    fixture.check_closed(&service).await;
    assert_eq!(peer.await.unwrap(), vec![vec![1197, 1110]]);
}

#[tokio::test]
async fn care32_connect_each_native_entry_wait_stops_later_frames_after_settings_edit() {
    for changed_command in [1110, 10102, 10300] {
        let mut fixture = Fixture::new(Channel::Gjx);
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut stages = stages(listener.local_addr().unwrap(), &fixture);
        stages.push(policy());
        let http = origin_staged::Transport::new(stages);
        let pause = WirePause::new();
        let peer = peer(
            listener,
            fixture.input.saved.role().clone(),
            true,
            Some((1, changed_command, pause.clone())),
        );
        let service = fixture.service(http.clone());
        let run = fixture.run(&service, CancellationToken::new());
        pause.wait().await;
        fixture.edit_settings();
        pause.release();
        assert!(run.await.unwrap().is_err(), "{changed_command}");
        fixture.check_closed(&service).await;
        let expected = match changed_command {
            1110 => vec![1197, 1110],
            10102 => vec![1197, 1110, 1197, 10102],
            10300 => vec![1197, 1110, 1197, 10102, 10300],
            _ => unreachable!(),
        };
        assert_eq!(peer.await.unwrap(), vec![vec![1197, 1110], expected]);
        assert_eq!(http.completed().0, 0);
    }
}

#[tokio::test]
async fn care32_connect_original_saved_selection_enters_exact_role_without_leaking_secrets() {
    let mut fixture = Fixture::new(Channel::Gjx);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut stages = stages(listener.local_addr().unwrap(), &fixture);
    stages.push(policy());
    let http = origin_staged::Transport::new(stages);
    let peer = peer(listener, fixture.input.saved.role().clone(), true, None);
    let service = fixture.service(http.clone());
    let result = fixture
        .run(&service, CancellationToken::new())
        .await
        .unwrap()
        .unwrap();
    assert!(result.connected);
    assert_eq!(result.selected.as_ref(), Some(fixture.input.saved.role()));
    {
        let held = service.context.lock().await;
        let context = held.as_ref().unwrap();
        assert!(context.account_guard.as_ref().unwrap().same(&fixture.guard));
        assert_eq!(context.password.as_str(), PASSWORD);
    }
    let raw = serde_json::to_string(&result).unwrap();
    for secret in [PASSWORD, "care32-code", "care32-token", "dpapi-user-v1"] {
        assert!(!raw.contains(secret), "{secret}");
    }
    assert_eq!(http.completed().0, 0);
    service.disconnect().await;
    fixture.check_closed(&service).await;
    assert_eq!(
        peer.await.unwrap(),
        vec![vec![1197, 1110], vec![1197, 1110, 1197, 10102, 10300]]
    );
}

#[tokio::test]
async fn care32_connect_cancelled_original_coordinator_token_starts_no_operation() {
    let mut fixture = Fixture::new(Channel::Gjx);
    let http = origin_staged::Transport::new(vec![]);
    let service = fixture.service(http.clone());
    let cancel = CancellationToken::new();
    cancel.cancel();
    let error = fixture.run(&service, cancel).await.unwrap().unwrap_err();
    assert!(error.contains("取消"));
    assert!(http.completed().1.is_empty());
    assert_eq!(service.generation.load(Ordering::SeqCst), 0);
    fixture.check_closed(&service).await;
}

#[tokio::test]
async fn care32_connect_original_cancel_between_query_and_entry_cannot_mint_new_operation() {
    let mut fixture = Fixture::new(Channel::Gjx);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let http = origin_staged::Transport::new(stages(listener.local_addr().unwrap(), &fixture));
    let peer = peer(listener, fixture.input.saved.role().clone(), false, None);
    let service = fixture.service(http.clone());
    let cancel = CancellationToken::new();
    let source = AdmittedSourceGuard::new(
        fixture.input.execution.clone(),
        fixture.prepared.clone(),
        cancel.clone(),
    )
    .unwrap();
    let selected = fixture.selected.take().unwrap();
    let queried = service
        .query_selected_roles_admitted(selected, Some(source.clone()))
        .await
        .unwrap();
    assert!(service.operation.lock().unwrap().is_none());
    let generation = service.generation.load(Ordering::SeqCst);
    cancel.cancel();
    let error = service
        .enter_admitted(
            queried.generation,
            fixture.input.saved.role().rid,
            fixture.input.saved.role().server_id.clone(),
            Some(source),
        )
        .await
        .unwrap_err();
    assert!(error.contains("取消"));
    assert_eq!(service.generation.load(Ordering::SeqCst), generation);
    assert_eq!(http.completed().0, 0);
    service
        .close_caretaker_context(queried.generation, &fixture.guard)
        .await;
    fixture.check_closed(&service).await;
    assert_eq!(peer.await.unwrap(), vec![vec![1197, 1110]]);
}

#[tokio::test]
async fn care32_connect_equivalent_new_account_owner_cannot_replace_original_preflight() {
    let mut fixture = Fixture::new(Channel::Gjx);
    let current = fixture.accounts.snapshot().unwrap();
    let replacement = fixture
        .accounts
        .select_batch(
            current.revision.as_deref(),
            std::slice::from_ref(&fixture.id),
        )
        .unwrap();
    let (_, selected) = replacement.into_iter().next().unwrap();
    fixture.selected = Some(selected);
    let http = origin_staged::Transport::new(vec![]);
    let service = fixture.service(http.clone());
    assert!(fixture
        .run(&service, CancellationToken::new())
        .await
        .unwrap()
        .is_err());
    assert!(http.completed().1.is_empty());
    assert_eq!(service.generation.load(Ordering::SeqCst), 0);
    fixture.check_closed(&service).await;
}

#[test]
fn care32_connect_actor_source_guard_requires_the_exact_original_account_owner() {
    let fixture = Fixture::new(Channel::Gjx);
    let source = AdmittedSourceGuard::new(
        fixture.input.execution.clone(),
        fixture.prepared.clone(),
        CancellationToken::new(),
    )
    .unwrap();
    source.recheck_account(&fixture.guard).unwrap();
    let snapshot = fixture.accounts.snapshot().unwrap();
    let selected = fixture
        .accounts
        .select_batch(
            snapshot.revision.as_deref(),
            std::slice::from_ref(&fixture.id),
        )
        .unwrap();
    let replacement = selected.guard_for(&fixture.id).unwrap().unwrap();
    replacement.recheck().unwrap();
    assert!(!fixture.guard.same(&replacement));
    assert!(source.recheck_account(&replacement).is_err());
    source.recheck_account(&fixture.guard).unwrap();
    assert!(!fixture
        .input
        .destination
        .path()
        .join("caretaker-events.sqlite3")
        .exists());
}

type UnpublishedPeer = Arc<std::sync::Mutex<Option<std::net::TcpStream>>>;

fn handoff_unpublished_peer(stream: TcpStream, bytes: Vec<u8>, target: &UnpublishedPeer) {
    let mut stream = stream.into_std().unwrap();
    stream.set_nonblocking(false).unwrap();
    stream
        .set_write_timeout(Some(Duration::from_millis(500)))
        .unwrap();
    std::io::Write::write_all(&mut stream, &bytes).unwrap();
    *target.lock().unwrap() = Some(stream);
}

fn unpublished_peer(
    listener: TcpListener,
    role: Role,
    changed_rediscovery: bool,
) -> (tokio::task::JoinHandle<Vec<Vec<u16>>>, UnpublishedPeer) {
    let target = Arc::new(std::sync::Mutex::new(None));
    let original_target = target.clone();
    let peer = tokio::spawn(async move {
        let mut observed = Vec::new();
        for connection in 0..2 {
            let (mut stream, _) = tokio::time::timeout(WAIT, listener.accept())
                .await
                .unwrap()
                .unwrap();
            let mut preamble = vec![0; crate::transport::PREAMBLE.len()];
            stream.read_exact(&mut preamble).await.unwrap();
            assert_eq!(preamble, crate::transport::PREAMBLE);
            assert_eq!(wire(&mut stream).await, Some(1197));
            assert_eq!(wire(&mut stream).await, Some(1110));
            let mut commands = vec![1197, 1110];
            let name = if connection == 1 && changed_rediscovery {
                "care32 rediscovery changed after original query"
            } else {
                role.name.as_str()
            };
            let roles = reply(
                1110,
                json!({
                    "code":1, "roles":[{
                        "rid":role.rid, "srv_id":role.server_id, "name":name, "lev":role.level
                    }]
                }),
            );
            if connection == 1 && changed_rediscovery {
                handoff_unpublished_peer(stream, roles, &original_target);
                observed.push(commands);
                return observed;
            }
            stream.write_all(&roles).await.unwrap();
            if connection == 0 {
                assert_eq!(wire(&mut stream).await, None);
                observed.push(commands);
                continue;
            }
            assert_eq!(wire(&mut stream).await, Some(1197));
            assert_eq!(wire(&mut stream).await, Some(10102));
            commands.extend([1197, 10102]);
            stream
                .write_all(&reply(
                    10102,
                    json!({
                        "code":1, "timestamp":1794268800u64
                    }),
                ))
                .await
                .unwrap();
            assert_eq!(wire(&mut stream).await, Some(10300));
            commands.push(10300);
            handoff_unpublished_peer(
                stream,
                reply(10302, json!({"lev":80,"coin":700,"activity":10})),
                &original_target,
            );
            observed.push(commands);
            return observed;
        }
        unreachable!("The admitted entry must own its exact second peer");
    });
    (peer, target)
}

fn assert_original_peer_closed_at_result(peer: &UnpublishedPeer) {
    // The current-thread runtime cannot run a dropped Session's cleanup during this read.
    let mut held = peer.lock().unwrap();
    let stream = held.as_mut().unwrap();
    stream
        .set_read_timeout(Some(Duration::from_millis(500)))
        .unwrap();
    let mut byte = [0; 1];
    assert_eq!(
        std::io::Read::read(stream, &mut byte)
            .expect("The original Actor was still live at return"),
        0,
        "No later login frame may follow the rejected unpublished connection",
    );
}

async fn unpublished_source_change(cancel_original: bool) {
    let mut fixture = Fixture::new(Channel::Gjx);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut stages = stages(listener.local_addr().unwrap(), &fixture);
    stages.push(policy());
    let http = origin_staged::Transport::new(stages);
    let (peer, original_peer) =
        unpublished_peer(listener, fixture.input.saved.role().clone(), false);
    let service = fixture.service(http.clone());
    let selected = fixture.selected.take().unwrap();
    let prepared = fixture.prepared.clone();
    let original = fixture.input.execution.clone();
    let worker = service.clone();
    let settings =
        crate::settings::Store::new(fixture.input.destination.path().join("settings.protected"));
    let cancel = CancellationToken::new();
    let original_cancel = cancel.clone();
    let fired = Arc::new(AtomicBool::new(false));
    let observed = fired.clone();
    let run = tokio::spawn(async move {
        PUBLISH_HOOK.with(|slot| {
            assert!(slot
                .borrow_mut()
                .replace(Box::new(move || {
                    assert!(!observed.swap(true, Ordering::SeqCst));
                    if cancel_original {
                        original_cancel.cancel();
                    } else {
                        let saved = settings.snapshot().unwrap();
                        settings
                            .save_task(
                                saved.revision.as_deref(),
                                "dispatch",
                                json!({"max_orders":2}),
                            )
                            .unwrap();
                    }
                }))
                .is_none());
        });
        let result = worker
            .connect_caretaker_selected(selected, original, prepared, cancel)
            .await;
        assert!(result.is_err());
        assert_original_peer_closed_at_result(&original_peer);
        result
    });
    let error = run.await.unwrap().unwrap_err();
    let commands = peer.await.unwrap();
    assert!(fired.load(Ordering::SeqCst));
    assert!(service.context.try_lock().unwrap().is_none());
    assert!(service.operation.lock().unwrap().is_none());
    if cancel_original {
        assert!(error.contains("取消"), "{error}");
        fixture.prepared.check_new_work().unwrap();
    } else {
        assert!(fixture.prepared.check_new_work().is_err());
    }
    assert_eq!(
        commands,
        vec![vec![1197, 1110], vec![1197, 1110, 1197, 10102, 10300]]
    );
    assert_eq!(http.completed().0, 0);
    fixture.check_closed(&service).await;
}

#[tokio::test]
async fn care32_connect_post_gateway_settings_edit_awaits_original_unpublished_session_close() {
    unpublished_source_change(false).await;
}

#[tokio::test]
async fn care32_connect_post_gateway_original_cancel_awaits_unpublished_session_close() {
    unpublished_source_change(true).await;
}

#[tokio::test]
async fn care32_connect_admitted_rediscovery_mismatch_awaits_original_session_close() {
    let mut fixture = Fixture::new(Channel::Gjx);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut stages = stages(listener.local_addr().unwrap(), &fixture);
    stages.push(policy());
    let http = origin_staged::Transport::new(stages);
    let (peer, original_peer) =
        unpublished_peer(listener, fixture.input.saved.role().clone(), true);
    let service = fixture.service(http.clone());
    let selected = fixture.selected.take().unwrap();
    let prepared = fixture.prepared.clone();
    let original = fixture.input.execution.clone();
    let worker = service.clone();
    let run = tokio::spawn(async move {
        let result = worker
            .connect_caretaker_selected(selected, original, prepared, CancellationToken::new())
            .await;
        assert!(result.is_err());
        assert_original_peer_closed_at_result(&original_peer);
        result
    });
    assert!(run.await.unwrap().is_err());
    let commands = peer.await.unwrap();
    assert!(service.context.try_lock().unwrap().is_none());
    assert!(service.operation.lock().unwrap().is_none());
    fixture.prepared.check_new_work().unwrap();
    assert_eq!(commands, vec![vec![1197, 1110], vec![1197, 1110]]);
    assert_eq!(http.completed().0, 0);
    fixture.check_closed(&service).await;
}
