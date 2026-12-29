use super::*;
use crate::{
    accounts::{AccountGuard, EditAccount, NewAccount},
    codec::{self, Codec},
    dispatch_plan::Entry,
    economic_callers::dispatch_plan::receipts::fixture::{imported, Input},
    login::{
        auth::origin_staged::{self, Pause, Stage},
        directory::{Directory, IdentityMode},
        gateway::Discovery,
        lease::Lease,
        recovery::Recovery,
    },
    tasks::ExecutionAdmission,
};
use reqwest::Method;
use serde_json::json;
use std::{collections::BTreeMap, sync::Arc};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::Semaphore,
};

const NOW: i64 = 1_793_621_877;
const GENERATION: u64 = 7;
const PASSWORD: &str = "care32-scheduler-original-private-password";
const POLICY: &str =
    "https://github.com/scxshhree/nvshen-daily-releases/releases/latest/download/update-policy.json";
const LICENSE: &str = "https://docs.qq.com/dop-api/opendoc";
const WAIT: Duration = Duration::from_secs(10);

fn policy() -> Stage {
    Stage {
        method: Method::GET,
        url: POLICY.into(),
        status: 200,
        body: include_str!("../../../../../data/published-update-policy.json").into(),
        pause: None,
    }
}

fn license(allowed: bool) -> Stage {
    Stage {
        method: Method::GET,
        url: LICENSE.into(),
        status: 200,
        body: json!({
            "enabled":true,"allow":[[if allowed {7} else {8},"ns_300"]],
            "deny":[],"expire":"","unknown_policy":"reject","deny_policy":"reject"
        })
        .to_string(),
        pause: None,
    }
}

fn ordinary_policy() -> Vec<Stage> {
    vec![policy(), license(true)]
}

#[derive(Clone, Copy)]
enum ClockReply {
    Time(u32),
    Malformed,
    Eof,
}

struct ClockPause {
    reached: Semaphore,
    released: Semaphore,
}

impl ClockPause {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            reached: Semaphore::new(0),
            released: Semaphore::new(0),
        })
    }

    async fn wait(&self) {
        tokio::time::timeout(WAIT, self.reached.acquire())
            .await
            .expect("The admitted scheduler clock did not reach its native wait")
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
            .expect("The original scheduler native clock was not released")
            .unwrap()
            .forget();
    }
}

async fn wire(stream: &mut TcpStream) -> Option<u16> {
    tokio::time::timeout(WAIT, async {
        let size = match stream.read_u32().await {
            Ok(size) => size,
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::UnexpectedEof
                        | std::io::ErrorKind::ConnectionReset
                        | std::io::ErrorKind::ConnectionAborted
                ) =>
            {
                return None
            }
            Err(error) => panic!("Scheduler loopback read failed: {error}"),
        };
        assert!((2..=4 * 1024 * 1024).contains(&size));
        let command = stream.read_u16().await.unwrap();
        let mut body = vec![0; size as usize - 2];
        stream.read_exact(&mut body).await.unwrap();
        Some(command)
    })
    .await
    .expect("The original scheduler connection did not close")
}

fn frame(command: u16, data: Value) -> Vec<u8> {
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    codec::frame(
        command,
        &codec::encode_fields(&codec.schema.recv[&command.to_string()], &data, 0).unwrap(),
    )
    .unwrap()
}

struct Fixture {
    input: Input,
    account_store: crate::accounts::Store,
    account_id: String,
    account_guard: AccountGuard,
    service: Arc<LoginService>,
    prepared: PreparedRead,
    http: origin_staged::Transport,
    peer: tokio::task::JoinHandle<Vec<u16>>,
}

impl Fixture {
    async fn new(stages: Vec<Stage>, reply: ClockReply, pause: Option<Arc<ClockPause>>) -> Self {
        let input = imported(json!({"max_orders":1}), Entry::Maintenance);
        let role = input.saved.role().clone();
        let account_store =
            crate::accounts::Store::new(input.destination.path().join("scheduler-accounts.json"));
        let saved = account_store
            .add(
                None,
                NewAccount {
                    account: "account".into(),
                    password: Zeroizing::new(PASSWORD.into()),
                    channel: Channel::Gjx,
                    note: "original scheduler selection".into(),
                    enabled: true,
                    binding: Some((&role).into()),
                },
            )
            .unwrap();
        let account_id = saved.accounts[0].id.clone();
        let selected = account_store
            .select_batch(saved.revision.as_deref(), std::slice::from_ref(&account_id))
            .unwrap();
        let account_guard = selected.guard_for(&account_id).unwrap().unwrap();
        let prepared = input
            .execution
            .preflight_dispatch_read("account", "gjx", &role, Entry::Maintenance)
            .unwrap()
            .bind_account_guard(Some(account_guard.clone()))
            .unwrap();
        drop(selected);
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let peer = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut preamble = vec![0; crate::transport::PREAMBLE.len()];
            stream.read_exact(&mut preamble).await.unwrap();
            assert_eq!(preamble, crate::transport::PREAMBLE);
            stream
                .write_all(&frame(
                    10301,
                    json!({"rid":role.rid,"srv_id":role.server_id,"name":role.name,
                        "lev":role.level}),
                ))
                .await
                .unwrap();
            let mut commands = Vec::new();
            while let Some(command) = wire(&mut stream).await {
                commands.push(command);
                assert_eq!(command, 1197, "Only a signed native clock may be sent");
                assert_eq!(wire(&mut stream).await, Some(1199));
                commands.push(1199);
                if let Some(pause) = &pause {
                    pause.block().await;
                }
                match reply {
                    ClockReply::Time(time) => stream
                        .write_all(&frame(1199, json!({"time":time})))
                        .await
                        .unwrap(),
                    ClockReply::Malformed => stream
                        .write_all(&codec::frame(1199, &[0]).unwrap())
                        .await
                        .unwrap(),
                    ClockReply::Eof => return commands,
                }
            }
            commands
        });
        let session = Session::connect(
            address,
            Arc::new(Codec::new(crate::PROTOCOL).unwrap()),
            &CancellationToken::new(),
        )
        .await
        .unwrap();
        let http = origin_staged::Transport::new(stages);
        let leases = input.destination.path().join("scheduler-leases");
        let mut service = LoginService::with_lease_root(leases.clone()).unwrap();
        service.client = AuthClient::with_origin_staged(http.clone()).unwrap();
        *service.context.lock().await = Some(Context {
            credentials: Credentials::new(
                "1".into(),
                "scheduler-private-code".into(),
                "scheduler-private-token".into(),
                false,
            )
            .unwrap(),
            account: Zeroizing::new("account".into()),
            password: Zeroizing::new(PASSWORD.into()),
            channel: Channel::Gjx,
            account_guard: Some(account_guard.clone()),
            directory: Directory {
                servers: BTreeMap::new(),
                origin: "http://127.0.0.1".into(),
                salt: Zeroizing::new("scheduler-private-salt".into()),
                identity_mode: IdentityMode::MappedIdentity,
            },
            discovery: Discovery::scripted_role(input.saved.role().clone()),
            session: Some(session),
            selected: Some(input.saved.role().clone()),
            assets: None,
            activities: None,
            activity_details: Default::default(),
            generation: GENERATION,
            _account_lease: Lease::account(&leases, "account", Channel::Gjx).unwrap(),
            role_lease: Some(Lease::role(&leases, 7, "ns_300").unwrap()),
            recovery: Recovery::default(),
        });
        Self {
            input,
            account_store,
            account_id,
            account_guard,
            service: Arc::new(service),
            prepared,
            http,
            peer,
        }
    }

    fn run(&self) -> tokio::task::JoinHandle<Result<SchedulerTime, String>> {
        let service = self.service.clone();
        let original = self.input.execution.clone();
        let prepared = self.prepared.clone();
        tokio::spawn(async move { service.scheduler_time(GENERATION, original, prepared).await })
    }

    fn edit_account(&self) {
        let saved = self.account_store.snapshot().unwrap();
        self.account_store
            .edit(
                saved.revision.as_deref(),
                &self.account_id,
                EditAccount {
                    account: "account".into(),
                    channel: Channel::Gjx,
                    note: "edited during original scheduler wait".into(),
                    enabled: true,
                    password: None,
                    clear_binding: false,
                },
            )
            .unwrap();
        assert!(self.account_guard.recheck().is_err());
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
    }

    async fn finish(self) -> Vec<u16> {
        assert!(self.service.operation.lock().unwrap().is_none());
        let raw = serde_json::to_string(&self.service.snapshot().await).unwrap();
        for secret in [
            PASSWORD,
            "scheduler-private-code",
            "scheduler-private-token",
            "scheduler-private-salt",
            "dpapi-user-v1",
        ] {
            assert!(!raw.contains(secret), "{secret}");
        }
        assert!(!self
            .input
            .destination
            .path()
            .join("free-rewards-v1.sqlite3")
            .exists());
        assert!(!self
            .input
            .destination
            .path()
            .join("run-history-v1.sqlite3")
            .exists());
        assert!(!self
            .input
            .destination
            .path()
            .join("caretaker.protected")
            .exists());
        assert!(!self
            .input
            .source
            .path()
            .join("diamond_spending.sqlite3")
            .exists());
        self.service.disconnect().await;
        self.peer.await.unwrap()
    }
}

async fn wait_requests(http: &origin_staged::Transport, count: usize) {
    tokio::time::timeout(WAIT, async {
        while http.completed().1.len() < count {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("The original scheduler policy stage did not run");
}

async fn wait_phase(service: &LoginService, phase: &str) {
    tokio::time::timeout(WAIT, async {
        while service.phase.lock().unwrap().as_str() != phase {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("The original scheduler operation did not reach its held-context stage");
}

#[test]
fn care32_scheduler_scalar_has_one_original_freshness_window_and_checked_wake_estimates() {
    let at = Instant::now();
    let fresh = SchedulerTime::for_test(NOW, at - Duration::from_secs(8));
    assert_eq!(fresh.fresh_seconds().unwrap(), NOW + 8);
    assert_eq!(fresh.sampled_at(), at - Duration::from_secs(8));
    let expired = SchedulerTime::for_test(NOW, at - Duration::from_secs(9));
    assert!(expired.fresh_seconds().is_err());
    assert_eq!(expired.estimated_seconds().unwrap(), NOW + 9);
    let future = SchedulerTime::for_test(NOW, at + Duration::from_secs(1));
    assert!(future.fresh_seconds().is_err());
    assert!(future.estimated_seconds().is_err());
    let overflow = SchedulerTime::for_test(i64::MAX, at - Duration::from_secs(2));
    assert!(overflow.estimated_seconds().is_err());
    let invalid = SchedulerTime::for_test(0, at);
    assert!(invalid.fresh_seconds().is_err());
}

#[tokio::test]
async fn care32_scheduler_reads_real_native_clock_without_business_or_reservation_authority() {
    let f = Fixture::new(ordinary_policy(), ClockReply::Time(NOW as u32), None).await;
    let protected = std::fs::read(f.input.destination.path().join("settings.protected")).unwrap();
    let accounts =
        std::fs::read(f.input.destination.path().join("scheduler-accounts.json")).unwrap();
    let sample = f.run().await.unwrap().unwrap();
    assert!((NOW..=NOW + 1).contains(&sample.fresh_seconds().unwrap()));
    assert!(sample.sampled_at() <= Instant::now());
    assert_eq!(f.http.completed().0, 0);
    f.prepared.check_new_work().unwrap();
    assert!(f.prepared.retained_plan().caretaker_owner().is_none());
    assert_eq!(
        std::fs::read(f.input.destination.path().join("settings.protected")).unwrap(),
        protected
    );
    assert_eq!(
        std::fs::read(f.input.destination.path().join("scheduler-accounts.json")).unwrap(),
        accounts
    );
    assert_eq!(f.finish().await, vec![1197, 1199]);
}

#[tokio::test]
async fn care32_scheduler_cached_native_clock_keeps_original_sample_instant() {
    let mut stages = ordinary_policy();
    stages.push(policy());
    let f = Fixture::new(stages, ClockReply::Time(NOW as u32), None).await;
    let first = f.run().await.unwrap().unwrap();
    tokio::time::sleep(Duration::from_millis(10)).await;
    let second = f.run().await.unwrap().unwrap();
    assert_eq!(first.sampled_at(), second.sampled_at());
    assert_eq!(f.http.completed().0, 0);
    assert_eq!(f.finish().await, vec![1197, 1199]);
}

#[tokio::test]
async fn care32_scheduler_each_policy_http_wait_stops_after_account_or_settings_edit() {
    for account in [false, true] {
        for index in 0..2 {
            let gate = Pause::new();
            let mut stages = ordinary_policy();
            stages[index].pause = Some(gate.clone());
            let f = Fixture::new(stages, ClockReply::Time(NOW as u32), None).await;
            let run = f.run();
            gate.wait().await;
            if account {
                f.edit_account();
            } else {
                f.edit_settings();
            }
            gate.release();
            assert!(run.await.unwrap().is_err(), "{account}/{index}");
            assert_eq!(f.http.completed().1.len(), index + 1);
            assert!(f.finish().await.is_empty());
        }
    }
}

#[tokio::test]
async fn care32_scheduler_context_wait_rechecks_original_source_before_policy() {
    for account in [false, true] {
        let f = Fixture::new(ordinary_policy(), ClockReply::Time(NOW as u32), None).await;
        let held = f.service.context.lock().await;
        let run = f.run();
        tokio::task::yield_now().await;
        if account {
            f.edit_account();
        } else {
            f.edit_settings();
        }
        drop(held);
        assert!(run.await.unwrap().is_err());
        assert!(f.http.completed().1.is_empty());
        assert!(f.finish().await.is_empty());
    }
}

#[tokio::test]
async fn care32_scheduler_version_and_license_lock_waits_recheck_original_settings() {
    for version in [false, true] {
        let f = Fixture::new(ordinary_policy(), ClockReply::Time(NOW as u32), None).await;
        if version {
            let held = f.service.version.lock().await;
            let run = f.run();
            wait_requests(&f.http, 1).await;
            f.edit_settings();
            drop(held);
            assert!(run.await.unwrap().is_err());
        } else {
            let held = f.service.license.lock().await;
            let run = f.run();
            wait_requests(&f.http, 1).await;
            f.edit_settings();
            drop(held);
            assert!(run.await.unwrap().is_err());
        }
        assert_eq!(f.http.completed().1.len(), 1);
        assert!(f.finish().await.is_empty());
    }
}

#[tokio::test]
async fn care32_scheduler_native_clock_wait_stops_on_each_original_source_edit() {
    for account in [false, true] {
        let gate = ClockPause::new();
        let f = Fixture::new(
            ordinary_policy(),
            ClockReply::Time(NOW as u32),
            Some(gate.clone()),
        )
        .await;
        let run = f.run();
        gate.wait().await;
        if account {
            f.edit_account();
        } else {
            f.edit_settings();
        }
        gate.release();
        assert!(run.await.unwrap().is_err());
        assert_eq!(f.http.completed().0, 0);
        assert_eq!(f.finish().await, vec![1197, 1199]);
    }
}

#[tokio::test]
async fn care32_scheduler_post_clock_license_wait_cannot_publish_edited_source() {
    let gate = ClockPause::new();
    let f = Fixture::new(
        ordinary_policy(),
        ClockReply::Time(NOW as u32),
        Some(gate.clone()),
    )
    .await;
    let run = f.run();
    gate.wait().await;
    let held = f.service.license.lock().await;
    gate.release();
    wait_phase(&f.service, "checkingSchedulerTimeLicense").await;
    f.edit_settings();
    drop(held);
    assert!(run.await.unwrap().is_err());
    assert_eq!(f.finish().await, vec![1197, 1199]);
}

#[tokio::test]
async fn care32_scheduler_cancelled_native_wait_finishes_operation_and_retains_original_context() {
    let gate = ClockPause::new();
    let f = Fixture::new(
        ordinary_policy(),
        ClockReply::Time(NOW as u32),
        Some(gate.clone()),
    )
    .await;
    let run = f.run();
    gate.wait().await;
    f.service.cancel();
    gate.release();
    assert!(run.await.unwrap().unwrap_err().contains("取消"));
    {
        let held = f.service.context.lock().await;
        let context = held.as_ref().unwrap();
        assert_eq!(context.generation, GENERATION);
        assert!(context
            .account_guard
            .as_ref()
            .unwrap()
            .same(&f.account_guard));
        assert_eq!(context.password.as_str(), PASSWORD);
    }
    assert_eq!(f.finish().await, vec![1197, 1199]);
}

#[tokio::test]
async fn care32_scheduler_bad_native_time_or_license_has_no_wall_clock_fallback() {
    for reply in [ClockReply::Time(0), ClockReply::Malformed, ClockReply::Eof] {
        let f = Fixture::new(ordinary_policy(), reply, None).await;
        assert!(f.run().await.unwrap().is_err());
        assert_eq!(f.finish().await, vec![1197, 1199]);
    }
    let f = Fixture::new(
        vec![policy(), license(false)],
        ClockReply::Time(NOW as u32),
        None,
    )
    .await;
    assert!(f.run().await.unwrap().is_err());
    assert!(f.finish().await.is_empty());
}

#[tokio::test]
async fn care32_scheduler_refuses_foreign_origin_role_lease_or_account_owner_before_policy() {
    for mismatch in 0..7 {
        let mut f = Fixture::new(ordinary_policy(), ClockReply::Time(NOW as u32), None).await;
        match mismatch {
            0 => {
                let foreign = ExecutionAdmission::load(
                    &crate::settings::Store::new(
                        f.input.destination.path().join("settings.protected"),
                    ),
                    f.input.execution.settings_revision(),
                    &f.input.destination.path().join("free-rewards-v1.sqlite3"),
                )
                .unwrap();
                let error = f
                    .service
                    .scheduler_time(GENERATION, foreign, f.prepared.clone())
                    .await
                    .unwrap_err();
                assert!(!error.contains(PASSWORD));
            }
            1 => {
                let mut held = f.service.context.lock().await;
                held.as_mut().unwrap().selected.as_mut().unwrap().name = "foreign-role".into();
                drop(held);
                assert!(f.run().await.unwrap().is_err());
            }
            2 => {
                f.service.context.lock().await.as_mut().unwrap().role_lease = None;
                assert!(f.run().await.unwrap().is_err());
            }
            3 => {
                f.service
                    .context
                    .lock()
                    .await
                    .as_mut()
                    .unwrap()
                    .account_guard = None;
                assert!(f.run().await.unwrap().is_err());
            }
            4 => {
                f.prepared = f
                    .input
                    .execution
                    .preflight_dispatch_read("account", "gjx", f.input.saved.role(), Entry::Manual)
                    .unwrap()
                    .bind_account_guard(Some(f.account_guard.clone()))
                    .unwrap();
                assert!(f.run().await.unwrap().is_err());
                assert_eq!(f.service.generation.load(Ordering::SeqCst), 0);
            }
            5 => {
                let saved = f.account_store.snapshot().unwrap();
                let other = f
                    .account_store
                    .select_batch(
                        saved.revision.as_deref(),
                        std::slice::from_ref(&f.account_id),
                    )
                    .unwrap();
                f.service
                    .context
                    .lock()
                    .await
                    .as_mut()
                    .unwrap()
                    .account_guard = other.guard_for(&f.account_id).unwrap();
                assert!(f.run().await.unwrap().is_err());
            }
            6 => {
                let leases = f.input.destination.path().join("scheduler-leases");
                f.service.context.lock().await.as_mut().unwrap().role_lease =
                    Some(Lease::role(&leases, 8, "ns_300").unwrap());
                assert!(f.run().await.unwrap().is_err());
            }
            _ => unreachable!(),
        }
        assert!(f.http.completed().1.is_empty());
        assert!(f.finish().await.is_empty());
    }
}

#[tokio::test]
async fn care32_scheduler_original_legacy_unknown_preflight_stops_before_policy_and_native() {
    let f = Fixture::new(ordinary_policy(), ClockReply::Time(NOW as u32), None).await;
    let identity = f.prepared.retained_plan().identity().to_owned();
    let original = serde_json::to_vec(&json!({
        "schema":1,"enabled":false,"roles":{
            identity:{"daily_blocked":{"dispatch":"care32-original-unknown"}}
        }
    }))
    .unwrap();
    let path = f.input.source.path().join("unattended.json");
    std::fs::write(&path, &original).unwrap();
    assert!(f.run().await.unwrap().is_err());
    assert!(f.http.completed().1.is_empty());
    assert_eq!(std::fs::read(path).unwrap(), original);
    assert!(f.finish().await.is_empty());
}
