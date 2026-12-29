use super::*;
use crate::{
    accounts::{AccountGuard, EditAccount, NewAccount, Store},
    login::{gateway::Role, Channel},
};
use std::future::Future;
use tokio::{net::TcpListener, sync::Semaphore};

const DEADLINE: Duration = Duration::from_secs(15);

struct Library {
    _dir: tempfile::TempDir,
    store: Store,
    revision: String,
    id: String,
    guard: AccountGuard,
    role: Role,
}

impl Library {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path().join("accounts.json"));
        let role = Role {
            rid: 30,
            server_id: "ns_300".into(),
            name: "Login30 Queue".into(),
            level: 50,
        };
        let mut account = NewAccount::temporary(
            "login30-queue".into(),
            "login30-queue-secret".into(),
            Channel::Gjx,
        );
        account.binding = Some((&role).into());
        let saved = store.add(None, account).unwrap();
        let id = saved.accounts[0].id.clone();
        let selection = store
            .select_batch(saved.revision.as_deref(), std::slice::from_ref(&id))
            .unwrap();
        let guard = selection.guard_for(&id).unwrap().unwrap();
        Self {
            _dir: dir,
            store,
            revision: saved.revision.unwrap(),
            id,
            guard,
            role,
        }
    }

    fn edit_note(&self) -> Result<(), crate::accounts::Error> {
        self.store
            .edit(
                Some(&self.revision),
                &self.id,
                EditAccount {
                    account: "login30-queue".into(),
                    channel: Channel::Gjx,
                    note: "edited during original queued or ACK wait".into(),
                    enabled: true,
                    password: None,
                    clear_binding: false,
                },
            )
            .map(|_| ())
    }

    async fn edit_while_ack_waits(&self) {
        bounded(async {
            loop {
                match self.edit_note() {
                    Ok(()) => break,
                    Err(crate::accounts::Error::Busy) => tokio::task::yield_now().await,
                    Err(error) => panic!("The original account edit failed: {error}"),
                }
            }
        })
        .await;
    }

    fn check_original_custody(&self) {
        assert_eq!(self.guard.recheck(), Err(crate::accounts::Error::Changed));
        self.guard
            .require_original("login30-queue", "gjx", &self.role)
            .unwrap();
    }
}

struct Gate {
    reached: Semaphore,
    released: Semaphore,
}

impl Gate {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            reached: Semaphore::new(0),
            released: Semaphore::new(0),
        })
    }

    async fn wait(&self) {
        bounded(self.reached.acquire()).await.unwrap().forget();
    }

    fn release(&self) {
        self.released.add_permits(1);
    }

    async fn block(&self) {
        self.reached.add_permits(1);
        bounded(self.released.acquire()).await.unwrap().forget();
    }
}

async fn bounded<T>(future: impl Future<Output = T>) -> T {
    tokio::time::timeout(DEADLINE, future)
        .await
        .expect("The original native login regression exceeded its deadline")
}

async fn connection() -> (Arc<Session>, TcpStream) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let session = Session::connect_with_heartbeat(
        listener.local_addr().unwrap(),
        Arc::new(Codec::new(crate::PROTOCOL).unwrap()),
        &CancellationToken::new(),
        Duration::from_secs(60),
    )
    .await
    .unwrap();
    let (mut peer, _) = bounded(listener.accept()).await.unwrap();
    let mut preamble = vec![0; PREAMBLE.len()];
    bounded(peer.read_exact(&mut preamble)).await.unwrap();
    assert_eq!(preamble, PREAMBLE);
    (Arc::new(session), peer)
}

async fn command(peer: &mut TcpStream) -> (u16, Vec<u8>) {
    bounded(async {
        loop {
            let size = peer.read_u32().await.unwrap();
            let command = peer.read_u16().await.unwrap();
            assert!((2..=(MAX_BODY as u32 + 2)).contains(&size));
            let mut body = vec![0; size as usize - 2];
            peer.read_exact(&mut body).await.unwrap();
            if command == 1197 {
                assert_eq!(body.len(), 44);
                continue;
            }
            return (command, body);
        }
    })
    .await
}

async fn eof(peer: &mut TcpStream) {
    let mut byte = [0];
    assert_eq!(
        bounded(peer.read(&mut byte)).await.unwrap(),
        0,
        "A refused later login stage sent bytes"
    );
}

fn spec(command: u16) -> RequestSpec {
    RequestSpec {
        command,
        expected: if command == 10300 { 10302 } else { command },
        effect: if command == 10102 {
            Effect::Mutation
        } else {
            Effect::ReadOnly
        },
        timeout: Duration::from_secs(5),
    }
}

fn body(command: u16) -> Vec<u8> {
    Codec::new(crate::PROTOCOL)
        .unwrap()
        .encode(
            command,
            &match command {
                1110 => json!({"args":[{"key":"account","val":"login30-queue"}]}),
                10102 => json!({"rid":30,"srv_id":"ns_300"}),
                10300 | 1199 => json!({}),
                _ => unreachable!(),
            },
        )
        .unwrap()
}

fn reply(command: u16) -> Vec<u8> {
    let value = match command {
        1110 => json!({"code":1,"roles":[]}),
        10102 => json!({"code":1,"timestamp":1794268800u64}),
        10302 => json!({"lev":50,"coin":300,"activity":10}),
        1199 => json!({"time":1794268800u64}),
        _ => unreachable!(),
    };
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    codec::frame(
        command,
        &codec::encode_fields(&codec.schema.recv[&command.to_string()], &value, 0).unwrap(),
    )
    .unwrap()
}

#[tokio::test]
async fn login30_queued_native_stages_recheck_original_source_before_wire() {
    for next_command in [1110, 10102, 10300] {
        let library = Library::new();
        let (session, mut peer) = connection().await;
        let first_read = Gate::new();
        let server_gate = first_read.clone();
        let server = tokio::spawn(async move {
            assert_eq!(command(&mut peer).await.0, 1199);
            server_gate.block().await;
            peer.write_all(&reply(1199)).await.unwrap();
            eof(&mut peer).await;
        });
        let original = session.clone();
        let first = tokio::spawn(async move {
            original
                .request_raw(spec(1199), body(1199), &CancellationToken::new())
                .await
        });
        first_read.wait().await;
        assert_eq!(session.messages.capacity(), 16);
        let original = session.clone();
        let guard = library.guard.clone();
        let queued = tokio::spawn(async move {
            original
                .request_account_stage(
                    spec(next_command),
                    body(next_command),
                    None,
                    &CancellationToken::new(),
                    Some(&guard),
                )
                .await
        });
        bounded(async {
            while session.messages.capacity() == 16 {
                assert!(!queued.is_finished());
                tokio::task::yield_now().await;
            }
        })
        .await;
        assert_eq!(session.messages.capacity(), 15);
        library.edit_note().unwrap();
        assert!(!queued.is_finished());
        first_read.release();
        bounded(first).await.unwrap().unwrap();
        let error = bounded(queued).await.unwrap().unwrap_err();
        assert_eq!(error, Error::before(Cause::ScopeChanged), "{next_command}");
        assert_eq!(error.outcome, Outcome::NotSent);
        library.check_original_custody();
        bounded(session.close()).await;
        bounded(server).await.unwrap();
    }
}

#[tokio::test]
async fn login30_original_guard_accepts_each_exact_native_command_effect_pair() {
    let library = Library::new();
    let (session, mut peer) = connection().await;
    let server = tokio::spawn(async move {
        for requested in [1110, 10102, 10300] {
            let observed = command(&mut peer).await;
            assert_eq!(observed, (requested, body(requested)));
            peer.write_all(&reply(spec(requested).expected))
                .await
                .unwrap();
        }
        eof(&mut peer).await;
    });
    let mut last_sequence = 0;
    for command in [1110, 10102, 10300] {
        let packet = bounded(session.request_account_stage(
            spec(command),
            body(command),
            Some(last_sequence),
            &CancellationToken::new(),
            Some(&library.guard),
        ))
        .await
        .unwrap();
        assert_eq!(packet.command, spec(command).expected);
        assert!(packet.sequence > last_sequence);
        last_sequence = packet.sequence;
    }
    assert_eq!(spec(10102).effect, Effect::Mutation);
    library.guard.recheck().unwrap();
    bounded(session.close()).await;
    bounded(server).await.unwrap();
}

#[tokio::test]
async fn login30_native_send_permit_is_released_before_the_original_ack_wait() {
    for command_id in [1110, 10102] {
        let library = Library::new();
        let (session, mut peer) = connection().await;
        let ack_wait = Gate::new();
        let gate = ack_wait.clone();
        let server = tokio::spawn(async move {
            assert_eq!(command(&mut peer).await, (command_id, body(command_id)));
            gate.block().await;
            peer.write_all(&reply(command_id)).await.unwrap();
            eof(&mut peer).await;
        });
        let original = session.clone();
        let guard = library.guard.clone();
        let request = tokio::spawn(async move {
            original
                .request_account_stage(
                    spec(command_id),
                    body(command_id),
                    None,
                    &CancellationToken::new(),
                    Some(&guard),
                )
                .await
        });
        ack_wait.wait().await;
        assert!(!request.is_finished());
        library.edit_while_ack_waits().await;
        assert!(!request.is_finished());
        library.check_original_custody();
        ack_wait.release();
        let original_ack = bounded(request).await.unwrap().unwrap();
        assert_eq!(original_ack.command, command_id);
        assert_eq!(original_ack.data.as_ref().unwrap()["code"], 1);
        let later = if command_id == 1110 { 10102 } else { 10300 };
        let error = session
            .request_account_stage(
                spec(later),
                body(later),
                None,
                &CancellationToken::new(),
                Some(&library.guard),
            )
            .await
            .unwrap_err();
        assert_eq!(error, Error::before(Cause::ScopeChanged));
        assert_eq!(session.messages.capacity(), 16);
        bounded(session.close()).await;
        bounded(server).await.unwrap();
    }
}

#[tokio::test]
async fn login30_mutating_role_entry_keeps_unknown_write_for_lost_partial_or_cancelled_reply() {
    for failure in ["lost", "partial", "cancel", "timeout"] {
        let library = Library::new();
        let (session, mut peer) = connection().await;
        let sent = Gate::new();
        let gate = sent.clone();
        let server = tokio::spawn(async move {
            assert_eq!(command(&mut peer).await, (10102, body(10102)));
            gate.block().await;
            match failure {
                "lost" => {}
                "partial" => {
                    let response = reply(10102);
                    peer.write_all(&response[..5]).await.unwrap();
                }
                "cancel" | "timeout" => eof(&mut peer).await,
                _ => unreachable!(),
            }
        });
        let original = session.clone();
        let guard = library.guard.clone();
        let cancel = CancellationToken::new();
        let request_cancel = cancel.clone();
        let request = tokio::spawn(async move {
            let mut stage = spec(10102);
            stage.timeout = Duration::from_secs(2);
            original
                .request_account_stage(stage, body(10102), None, &request_cancel, Some(&guard))
                .await
        });
        sent.wait().await;
        assert!(!request.is_finished());
        if failure == "cancel" {
            cancel.cancel();
        }
        sent.release();
        let error = bounded(request).await.unwrap().unwrap_err();
        assert_eq!(error.outcome, Outcome::UnknownWrite, "{failure}");
        assert_eq!(
            error.cause,
            match failure {
                "lost" | "partial" => Cause::Disconnected,
                "cancel" => Cause::Cancelled,
                "timeout" => Cause::Timeout,
                _ => unreachable!(),
            },
            "{failure}"
        );
        library.guard.recheck().unwrap();
        bounded(session.close()).await;
        bounded(server).await.unwrap();
    }
}

#[tokio::test]
async fn login30_invalid_native_command_effect_pairs_refuse_before_enqueue_or_wire() {
    let library = Library::new();
    let (session, mut peer) = connection().await;
    let server = tokio::spawn(async move { eof(&mut peer).await });
    for (command, effect) in [
        (1110, Effect::Mutation),
        (10102, Effect::ReadOnly),
        (10300, Effect::Mutation),
        (1199, Effect::ReadOnly),
        (23802, Effect::Mutation),
    ] {
        let error = session
            .request_account_stage(
                RequestSpec {
                    command,
                    expected: command,
                    effect,
                    timeout: Duration::from_secs(1),
                },
                vec![],
                None,
                &CancellationToken::new(),
                Some(&library.guard),
            )
            .await
            .unwrap_err();
        assert_eq!(error, Error::before(Cause::InvalidPacket), "{command}");
        assert_eq!(session.messages.capacity(), 16);
    }
    library.guard.recheck().unwrap();
    bounded(session.close()).await;
    bounded(server).await.unwrap();
}
