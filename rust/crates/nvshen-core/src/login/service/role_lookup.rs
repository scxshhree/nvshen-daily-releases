use super::*;
use crate::accounts::{self, SelectedLogin, Store, Summary};
use std::future::Future;
use tokio::task::JoinSet;

const PARALLEL_LOOKUPS: usize = 12;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RoleLookupResult {
    cancelled: bool,
    snapshot: accounts::Snapshot,
    rows: Vec<LookupRow>,
}

#[derive(Serialize)]
struct LookupRow {
    id: String,
    count: Option<usize>,
    error: Option<String>,
}

type RowResult = (String, Result<Vec<Role>, String>);

struct LookupOperation<'a> {
    service: &'a LoginService,
    operation: Operation,
}

impl Drop for LookupOperation<'_> {
    fn drop(&mut self) {
        self.service.finish(&self.operation);
    }
}

impl LoginService {
    pub async fn query_saved_account_roles(
        &self,
        store: Store,
        revision: Option<String>,
        ids: Vec<String>,
    ) -> Result<RoleLookupResult, String> {
        let held = LookupOperation {
            service: self,
            operation: self.begin_page()?,
        };
        let operation = &held.operation;
        let input = store.clone();
        let expected = revision.clone();
        let selection = tokio::task::spawn_blocking(move || {
            input.select_role_lookup(expected.as_deref(), &ids)
        })
        .await;
        if self.active(operation).is_err() {
            return cancelled(store).await;
        }
        let selected = selection
            .map_err(|_| "批量查询账号读取未完成")?
            .map_err(|error| error.to_string())?;
        super::super::legacy_process::ensure_absent()?;
        let selected = selected.into_iter().collect::<Vec<_>>();
        let first = selected.first().ok_or("没有选中账号")?;
        let policy = self.check_policy_for(operation, first.1.guard()).await;
        if self.active(operation).is_err() {
            return cancelled(store).await;
        }
        policy?;
        self.phase("queryingRoles");
        let results = collect_roles(selected, &operation.cancel, |account, stop| {
            let root = self.lease_root.clone();
            let client = self.client.for_account(account.guard().cloned());
            lookup_one(root, client, account, stop)
        })
        .await;
        if !self.seal_role_lookup(operation)? {
            return cancelled(store).await;
        }
        let results = results?;
        let mut updates = Vec::new();
        let mut rows = Vec::with_capacity(results.len());
        for (id, result) in results {
            match result {
                Ok(roles) => {
                    rows.push(LookupRow {
                        id: id.clone(),
                        count: Some(roles.len()),
                        error: None,
                    });
                    updates.push((id, roles));
                }
                Err(error) => rows.push(LookupRow {
                    id,
                    count: None,
                    error: Some(error),
                }),
            }
        }
        let snapshot = tokio::task::spawn_blocking(move || {
            store.commit_role_lookup(revision.as_deref(), &updates)
        })
        .await
        .map_err(|_| "角色缓存保存未完成")?
        .map_err(|error| error.to_string())?;
        Ok(RoleLookupResult {
            cancelled: false,
            snapshot,
            rows,
        })
    }

    fn seal_role_lookup(&self, operation: &Operation) -> Result<bool, String> {
        let mut current = self.operation.lock().map_err(|_| "操作状态不可用")?;
        if self.active(operation).is_err() {
            return Ok(false);
        }
        let current = current
            .as_mut()
            .filter(|current| current.generation == operation.generation)
            .ok_or("角色查询已失效")?;
        // After the local commit is admitted, a stop must not claim it prevented the write.
        current.page_request = None;
        Ok(true)
    }
}

async fn cancelled(store: Store) -> Result<RoleLookupResult, String> {
    let snapshot = tokio::task::spawn_blocking(move || store.snapshot())
        .await
        .map_err(|_| "账号读取未完成")?
        .map_err(|error| error.to_string())?;
    Ok(RoleLookupResult {
        cancelled: true,
        snapshot,
        rows: Vec::new(),
    })
}

async fn collect_roles<F, Fut>(
    selected: Vec<(Summary, SelectedLogin)>,
    cancel: &CancellationToken,
    lookup: F,
) -> Result<Vec<RowResult>, String>
where
    F: Fn(SelectedLogin, CancellationToken) -> Fut,
    Fut: Future<Output = Result<Vec<Role>, String>> + Send + 'static,
{
    let mut queue = selected.into_iter().enumerate();
    let mut running = JoinSet::new();
    let mut results = Vec::new();
    let worker_stop = cancel.child_token();
    loop {
        while running.len() < PARALLEL_LOOKUPS && !cancel.is_cancelled() {
            let Some((index, (summary, selected))) = queue.next() else {
                break;
            };
            let query = lookup(selected, worker_stop.clone());
            running.spawn(async move { (index, (summary.id, query.await)) });
        }
        match running.join_next().await {
            Some(Ok(row)) => results.push(row),
            Some(Err(_)) => {
                worker_stop.cancel();
                while running.join_next().await.is_some() {}
                return Err("角色查询线程未正常结束，未更新缓存".into());
            }
            None => break,
        }
    }
    results.sort_unstable_by_key(|(index, _)| *index);
    Ok(results.into_iter().map(|(_, row)| row).collect())
}

async fn lookup_one(
    lease_root: std::path::PathBuf,
    client: AuthClient,
    selected: SelectedLogin,
    cancel: CancellationToken,
) -> Result<Vec<Role>, String> {
    selected.recheck().map_err(|error| error.to_string())?;
    let (login, guard) = selected.into_parts();
    let _lease = super::super::lease::Lease::account(&lease_root, &login.account, login.channel)?;
    let target = login
        .binding
        .as_ref()
        .map(|binding| binding.server_id.as_str());
    let credentials = client
        .authenticate(&login.account, &login.password, login.channel, &cancel)
        .await
        .map_err(|error| login_stage_error("渠道登录", error))?;
    let directory = client
        .prepare_directory(&credentials, login.channel, target, &cancel)
        .await
        .map_err(|error| login_stage_error("读取区服目录", error))?;
    let hints = match target {
        Some(_) => Vec::new(),
        None => client
            .fetch_role_hints(&directory, &credentials, login.channel, &cancel)
            .await
            .map_err(|error| login_stage_error("查询角色区服线索", error))?,
    };
    if hints.is_empty() && target.is_none() {
        return Err("未查到角色区服线索".into());
    }
    discover_lookup_roles(
        &login,
        &credentials,
        &directory,
        &hints,
        &cancel,
        guard.as_ref(),
    )
    .await
}

async fn discover_lookup_roles(
    login: &accounts::LoginAccount,
    credentials: &Credentials,
    directory: &Directory,
    hints: &[String],
    cancel: &CancellationToken,
    guard: Option<&accounts::AccountGuard>,
) -> Result<Vec<Role>, String> {
    let target = login
        .binding
        .as_ref()
        .map(|binding| binding.server_id.as_str());
    let discovery = gateway::discover_for_account(
        credentials,
        &login.account,
        login.channel,
        directory,
        hints,
        target,
        cancel,
        guard,
    )
    .await
    .map_err(|error| login_stage_error("核验角色", error))?;
    if !discovery.complete
        || discovery.roles.is_empty()
        || discovery.roles.len() > 1024
        || discovery
            .roles
            .iter()
            .any(|role| role.name.chars().any(char::is_control))
    {
        return Err("本次未取得完整的角色列表".into());
    }
    if login.binding.as_ref().is_some_and(|binding| {
        discovery
            .roles
            .iter()
            .filter(|role| {
                role.rid == binding.rid
                    && role.server_id == binding.server_id
                    && role.name == binding.name
            })
            .count()
            != 1
    }) {
        return Err("本次未唯一返回已绑定角色".into());
    }
    Ok(discovery.roles)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::{BatchSelection, LoginAccount};
    use std::time::Duration;
    use tokio::sync::{Barrier, Notify};

    #[tokio::test]
    async fn role129_wire_requires_exact_role_and_only_sends_discovery() {
        use crate::codec::{encode_fields, frame, Codec};
        use crate::login::directory::{IdentityMode, Server};
        use serde_json::json;
        use tokio::{
            io::{AsyncReadExt, AsyncWriteExt},
            net::TcpListener,
        };

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let replies = [
            json!([{"rid":7,"srv_id":"ns_301","name":"Exact","lev":0},
                   {"rid":7,"srv_id":"ns_302","name":"Other","lev":100}]),
            json!([{"rid":7,"srv_id":"ns_302","name":"Exact","lev":100}]),
            json!([{"rid":7,"srv_id":"ns_301","name":"Other","lev":100}]),
            json!([]),
        ];
        let server = async move {
            let codec = Codec::new(crate::PROTOCOL).unwrap();
            for roles in replies {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut preamble = vec![0; crate::transport::PREAMBLE.len()];
                stream.read_exact(&mut preamble).await.unwrap();
                assert_eq!(preamble, crate::transport::PREAMBLE);
                for expected in [1197, 1110] {
                    let size = stream.read_u32().await.unwrap();
                    assert_eq!(stream.read_u16().await.unwrap(), expected);
                    let mut request = vec![0; size as usize - 2];
                    stream.read_exact(&mut request).await.unwrap();
                }
                let body = encode_fields(
                    &codec.schema.recv["1110"],
                    &json!({"code":1,"roles":roles}),
                    0,
                )
                .unwrap();
                stream
                    .write_all(&frame(1110, &body).unwrap())
                    .await
                    .unwrap();
                let mut next = [0];
                assert_eq!(
                    stream.read(&mut next).await.unwrap(),
                    0,
                    "lookup sent another command"
                );
            }
        };
        let directory = Directory {
            servers: [(
                "ns_301".into(),
                Server {
                    id: "ns_301".into(),
                    host: addr.ip(),
                    port: addr.port(),
                    name: "fixture".into(),
                },
            )]
            .into_iter()
            .collect(),
            origin: "http://fixture.invalid".into(),
            salt: Zeroizing::new("fixture-salt".into()),
            identity_mode: IdentityMode::MappedIdentity,
        };
        let login = LoginAccount {
            account: Zeroizing::new("wire-fixture".into()),
            password: Zeroizing::new("test-only-password".into()),
            channel: Channel::Gjx,
            binding: Some(accounts::Binding {
                rid: 7,
                server_id: "ns_301".into(),
                name: "Exact".into(),
            }),
        };
        let credentials = Credentials::new(
            "42".into(),
            "fixture-code".into(),
            "fixture-token".into(),
            false,
        )
        .unwrap();
        let cancel = CancellationToken::new();
        let client = async {
            for index in 0..4 {
                let result =
                    discover_lookup_roles(&login, &credentials, &directory, &[], &cancel, None)
                        .await;
                match index {
                    0 => {
                        let roles = result.unwrap();
                        assert_eq!(roles.len(), 2);
                        assert_eq!((roles[0].name.as_str(), roles[0].level), ("Exact", 0));
                        assert_eq!((roles[1].name.as_str(), roles[1].level), ("Other", 100));
                    }
                    _ => assert!(result.is_err()),
                }
            }
        };
        tokio::time::timeout(Duration::from_secs(5), async {
            tokio::join!(server, client)
        })
        .await
        .unwrap();
    }

    fn selections(count: usize) -> Vec<(Summary, SelectedLogin)> {
        BatchSelection::fixture(
            (0..count)
                .map(|index| {
                    let id = index.to_string();
                    let login = LoginAccount {
                        account: Zeroizing::new(id.clone()),
                        password: Zeroizing::new("test-only-password".into()),
                        channel: Channel::Gjx,
                        binding: None,
                    };
                    (
                        Summary {
                            id: id.clone(),
                            account: id,
                            channel: Channel::Gjx,
                            note: String::new(),
                            enabled: true,
                            primary_role: None,
                            has_password: true,
                        },
                        login,
                    )
                })
                .collect(),
        )
        .into_iter()
        .collect()
    }

    #[tokio::test]
    async fn role129_preserves_exact_order_and_contains_per_account_failures() {
        let barrier = std::sync::Arc::new(Barrier::new(PARALLEL_LOOKUPS));
        let stop = CancellationToken::new();
        let count = PARALLEL_LOOKUPS * 2;
        let read = collect_roles(selections(count), &stop, |selected, _| {
            let middle = barrier.clone();
            async move {
                let (login, _) = selected.into_parts();
                middle.wait().await;
                let index = login.account.parse::<u32>().unwrap();
                if index == 2 {
                    Err("simulated account failure".into())
                } else {
                    Ok(vec![Role {
                        rid: index + 1,
                        server_id: "ns_301".into(),
                        name: "Test".into(),
                        level: 1,
                    }])
                }
            }
        });
        let rows = tokio::time::timeout(Duration::from_secs(3), read)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(rows.len(), count);
        for (index, (id, result)) in rows.into_iter().enumerate() {
            assert_eq!(id, index.to_string());
            if index == 2 {
                assert_eq!(result.unwrap_err(), "simulated account failure");
            } else {
                assert_eq!(result.unwrap()[0].rid, index as u32 + 1);
            }
        }
    }

    #[tokio::test]
    async fn role129_stop_drains_active_workers_without_starting_queued_accounts() {
        let stop = CancellationToken::new();
        let entered = Notify::new();
        let started = std::sync::atomic::AtomicUsize::new(0);
        let read = collect_roles(selections(PARALLEL_LOOKUPS + 3), &stop, |_, worker| {
            if started.fetch_add(1, Ordering::SeqCst) + 1 == PARALLEL_LOOKUPS {
                entered.notify_one();
            }
            async move {
                worker.cancelled().await;
                Err("cancelled test worker".into())
            }
        });
        let stop_after_first_wave = async {
            entered.notified().await;
            stop.cancel();
        };
        let (rows, ()) = tokio::time::timeout(Duration::from_secs(3), async {
            tokio::join!(read, stop_after_first_wave)
        })
        .await
        .unwrap();
        assert_eq!(started.load(Ordering::SeqCst), PARALLEL_LOOKUPS);
        assert_eq!(rows.unwrap().len(), PARALLEL_LOOKUPS);
    }

    #[tokio::test]
    async fn role129_only_original_stop_can_prevent_commit() {
        let service = LoginService::new().unwrap();
        let id = ForegroundRequestId(uuid::Uuid::new_v4());
        let wrong = ForegroundRequestId(uuid::Uuid::new_v4());
        id.run(async {
            let held = LookupOperation {
                service: &service,
                operation: service.begin_page().unwrap(),
            };
            assert!(!service.stop_foreground_request(wrong).unwrap());
            assert!(service.stop_foreground_request(id).unwrap());
            assert!(!service.seal_role_lookup(&held.operation).unwrap());
        })
        .await;
        id.run(async {
            let held = LookupOperation {
                service: &service,
                operation: service.begin_page().unwrap(),
            };
            assert!(service.seal_role_lookup(&held.operation).unwrap());
            assert!(!service.stop_foreground_request(id).unwrap());
            assert!(service.begin().is_err());
        })
        .await;
        assert!(service.operation.lock().unwrap().is_none());
    }
}
