//! Loopback-only fixtures; never use installed accounts or business data.
use super::*;
use crate::{
    economic::{tower::sweep::TowerSweepOutcome, Journal},
    economic_callers::ExecutionAdmission,
    settings::Store,
    tower::native::sweep::TowerSweep,
};
use std::time::Instant as StdInstant;

pub(crate) const NOW: i64 = 1_793_621_877;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Case {
    Success,
    Reject,
    AckOnly,
    WrongDaily,
    WrongQuota,
    Offset,
    RedOffset,
    Disconnect,
    DoubleAck,
    RoleRestore,
    DayChange,
    WalletRole,
    NoQuota,
    InCombat,
    SecondWrongDaily,
    QueuedRoleChange,
    Evicted,
    UnknownResult,
    WrongMetadata,
    FloorChange,
}
#[derive(Clone, Copy)]
pub(crate) struct State {
    pub(crate) count: u8,
    pub(crate) bought: u8,
    pub(crate) daily: u8,
    pub(crate) floor: u32,
    pub(crate) gold: u32,
    pub(crate) accept_time: u32,
}
impl Default for State {
    fn default() -> Self {
        Self {
            count: 2,
            bought: 0,
            daily: 0,
            floor: 77,
            gold: 5000,
            accept_time: 1_793_600_000,
        }
    }
}
pub(crate) struct Trace {
    pub(crate) commands: Vec<u16>,
    pub(crate) mutations: Vec<u16>,
}
pub(crate) struct Harness {
    pub(crate) session: Session,
    pub(crate) cancel: CancellationToken,
    pub(crate) source: tempfile::TempDir,
    pub(crate) destination: tempfile::TempDir,
    pub(crate) store: Store,
    pub(crate) revision: Option<String>,
    pub(crate) admission: ExecutionAdmission,
    pub(crate) role: crate::login::gateway::Role,
    pub(crate) scope: crate::run_scope::RunScope,
    pub(crate) clock: NativeTime,
    queue_ready: Option<oneshot::Receiver<()>>,
    queue_release: Option<oneshot::Sender<()>>,
    actor: tokio::task::JoinHandle<()>,
    peer: tokio::task::JoinHandle<Trace>,
}
pub(crate) fn row() -> Value {
    json!({"times":3,"max_buy":1,"daily_only":true,"sweep_to":0,"dry_run":false,"mode":"sweep"})
}
fn frame(command: u16, value: Value) -> Vec<u8> {
    let codec = Codec::bundled().unwrap();
    let body = codec::encode_fields(&codec.schema.recv[&command.to_string()], &value, 0).unwrap();
    codec::frame(command, &body).unwrap()
}
fn role_frame(rid: u32) -> Vec<u8> {
    frame(
        10301,
        json!({"rid":rid,"srv_id":"ns_300","name":if rid==7 {"Fixture"} else {"Other"},"lev":80}),
    )
}
fn quota(state: State) -> Vec<u8> {
    frame(
        11320,
        json!({
            "result":1,"msg":"","max_tower":state.floor,"count":state.count,"buy_count":state.bought,
            "award_list":[{"id":1,"status":0}]
        }),
    )
}
fn daily(state: State) -> Vec<u8> {
    frame(
        10400,
        json!({"quest_list":[{
            "id":90012,"finish":u8::from(state.daily==3),"accept_time":state.accept_time,
            "progress":[{"id":1,"finish":0,"target":0,"target_val":3,"value":state.daily,"ext_data":[]}]
        }]}),
    )
}
fn wallet(state: State) -> Vec<u8> {
    frame(
        10302,
        json!({"lev":80,"coin":50000,"gold":state.gold,"red_gold":0}),
    )
}
fn seed(state: State) -> Vec<u8> {
    let mut output = role_frame(7);
    output.extend(quota(state));
    output.extend(daily(state));
    output.extend(frame(20030, json!({"is_in_combat":0})));
    output.extend(wallet(state));
    output.extend(frame(1199, json!({"time":NOW})));
    output
}
async fn wire(peer: &mut TcpStream) -> std::io::Result<(u16, Vec<u8>)> {
    let size = peer.read_u32().await? as usize;
    if !(2..=1024).contains(&size) {
        return Err(std::io::Error::from(std::io::ErrorKind::InvalidData));
    }
    let command = peer.read_u16().await?;
    let mut body = vec![0; size - 2];
    peer.read_exact(&mut body).await?;
    Ok((command, body))
}

#[cfg(windows)]
#[path = "tower_daily_workspace_tests.rs"]
mod daily_workspace_tests;

impl Harness {
    #[cfg(windows)]
    pub(crate) async fn new(case: Case, saved_row: Option<Value>, initial: State) -> Self {
        Self::new_with_arena295(case, saved_row, initial, None).await
    }
    #[cfg(windows)]
    async fn new_with_arena295(
        case: Case, saved_row: Option<Value>, initial: State, arena: Option<Value>,
    ) -> Self {
        let source = tempfile::tempdir().unwrap();
        let destination = tempfile::tempdir().unwrap();
        let requested_floor = saved_row
            .as_ref()
            .and_then(|row| row["sweep_to"].as_u64())
            .filter(|floor| *floor > 0)
            .unwrap_or(u64::from(initial.floor)) as u32;
        let mut params = saved_row.map_or(json!({}), |row| json!({"tower":row}));
        if let Some(arena) = arena {
            params["arena"] = arena;
        }
        std::fs::write(
            source.path().join("task_params.json"),
            serde_json::to_vec(&params).unwrap(),
        )
        .unwrap();
        let mut care = crate::care::defaults();
        care["spending"] = serde_json::to_value(crate::spending::Policy::default()).unwrap();
        std::fs::write(
            source.path().join("unattended_settings.json"),
            serde_json::to_vec(&care).unwrap(),
        )
        .unwrap();
        let store = Store::new(destination.path().join("settings.protected"));
        let saved = store.import_folder(None, source.path()).unwrap();
        let admission = ExecutionAdmission::load(
            &store,
            saved.revision.as_deref(),
            &destination.path().join("free-rewards-v1.sqlite3"),
        )
        .unwrap();
        let (session, mut actor, mut peer, _, _) = close_diagnostic_tests::seeded_actor().await;
        actor.heartbeat_interval = Duration::from_secs(3600);
        let seed = seed(initial);
        let started = StdInstant::now();
        peer.write_all(&seed).await.unwrap();
        tokio::time::timeout(Duration::from_secs(8), actor.stream.readable())
            .await
            .unwrap()
            .unwrap();
        actor.drain_scope_input().unwrap();
        let actor = tokio::spawn(actor.run());
        let (ready_send, ready_receive) = oneshot::channel();
        let (release_send, release_receive) = oneshot::channel();
        let peer = tokio::spawn(async move {
            let codec = Codec::new(crate::PROTOCOL).unwrap();
            let mut state = initial;
            let mut trace = Trace {
                commands: vec![],
                mutations: vec![],
            };
            let mut signed = false;
            let mut ready_send = Some(ready_send);
            let mut release_receive = Some(release_receive);
            loop {
                let received = tokio::time::timeout(Duration::from_secs(15), wire(&mut peer))
                    .await
                    .expect("fixture client must close");
                let (command, body) = match received {
                    Ok(value) => value,
                    Err(error)
                        if matches!(
                            error.kind(),
                            std::io::ErrorKind::UnexpectedEof | std::io::ErrorKind::ConnectionReset
                        ) =>
                    {
                        break
                    }
                    Err(error) => panic!("fixture wire: {error}"),
                };
                if command == 1197 {
                    assert!(!signed);
                    assert_eq!(body.len(), 44);
                    signed = true;
                    continue;
                }
                assert_eq!(signed, needs_signature(command), "signature for {command}");
                signed = false;
                trace.commands.push(command);
                let mutated = !trace.mutations.is_empty();
                let output = match command {
                    10905 => {
                        assert_eq!(case, Case::QueuedRoleChange);
                        ready_send.take().unwrap().send(()).unwrap();
                        release_receive.take().unwrap().await.unwrap();
                        let mut output = role_frame(8);
                        output.extend(frame(10905, json!({"world_lev":90})));
                        output
                    }
                    11320 => {
                        assert!(body.is_empty());
                        if case == Case::NoQuota {
                            frame(
                                11320,
                                json!({
                                    "result":0,"msg":"","max_tower":77,"count":2,"buy_count":0,"award_list":[]
                                }),
                            )
                        } else {
                            quota(state)
                        }
                    }
                    10400 => {
                        assert!(body.is_empty());
                        daily(state)
                    }
                    20030 => {
                        assert!(body.is_empty());
                        frame(
                            20030,
                            json!({"is_in_combat":u8::from(case==Case::InCombat)}),
                        )
                    }
                    10300 => {
                        assert!(body.is_empty());
                        let mut output = if case == Case::WalletRole {
                            role_frame(7)
                        } else {
                            vec![]
                        };
                        output.extend(wallet(state));
                        output
                    }
                    1199 => {
                        assert!(body.is_empty());
                        frame(
                            1199,
                            json!({"time":NOW+started.elapsed().as_secs() as i64
                            + if case==Case::DayChange && mutated {86400} else {0}}),
                        )
                    }
                    11324 | 11321 => {
                        if command == 11324 {
                            assert_eq!(
                                body,
                                codec
                                    .encode(11324, &json!({"tower":requested_floor}))
                                    .unwrap()
                            );
                            assert!(state.count > 0, "positive quota at wire");
                        } else {
                            assert!(body.is_empty());
                            assert_eq!(state.count, 0);
                            assert_eq!(state.bought, 0);
                        }
                        trace.mutations.push(command);
                        assert!(trace.mutations.len() <= 4, "finite mutation bound");
                        if case == Case::Disconnect {
                            break;
                        }
                        let before = state;
                        let positive = case != Case::Reject;
                        if positive {
                            if command == 11324 {
                                state.count -= 1;
                                state.daily = state.daily.saturating_add(1).min(3);
                            } else {
                                state.count = 1;
                                state.bought = 1;
                                state.gold -= 20;
                            }
                        }
                        if case == Case::WrongDaily
                            || case == Case::SecondWrongDaily && trace.mutations.len() == 2
                        {
                            state.daily = before.daily;
                        }
                        if case == Case::WrongQuota {
                            state.count = before.count;
                        }
                        if case == Case::WrongMetadata {
                            state.accept_time += 1;
                        }
                        if case == Case::FloorChange {
                            state.floor += 1;
                        }
                        let ack_count = state.count;
                        let ack_bought = state.bought;
                        if case == Case::AckOnly {
                            state = before;
                        }
                        let result = if case == Case::UnknownResult {
                            2
                        } else {
                            u8::from(positive)
                        };
                        let ack = frame(
                            command,
                            json!({"result":result,"msg":"","count":ack_count,"buy_count":ack_bought}),
                        );
                        let mut output = vec![];
                        if case == Case::RoleRestore {
                            output.extend(role_frame(8));
                            output.extend(role_frame(7));
                        }
                        output.extend(&ack);
                        if case == Case::DoubleAck {
                            output.extend(ack);
                        }
                        if case == Case::Evicted {
                            for _ in 0..140 {
                                output.extend(frame(10905, json!({"world_lev":90})));
                            }
                        }
                        if case == Case::Offset {
                            for gold in [state.gold - 1, state.gold] {
                                output.extend(frame(
                                    10305,
                                    json!({"assets":[{"label":3,"val":gold}]}),
                                ));
                            }
                        }
                        if case == Case::RedOffset {
                            for red in [1, 0] {
                                output.extend(frame(
                                    10305,
                                    json!({"assets":[{"label":4,"val":red}]}),
                                ));
                            }
                        }
                        output
                    }
                    _ => panic!("unregistered fixture command {command}"),
                };
                peer.write_all(&output).await.unwrap();
            }
            assert!(!signed, "no orphan signature");
            trace
        });
        let cancel = CancellationToken::new();
        let clock = session
            .observe_clock_for(&cancel, crate::run_scope::NativeClockUse::Observation)
            .await
            .unwrap();
        let role = crate::login::gateway::Role {
            rid: 7,
            server_id: "ns_300".into(),
            name: "Fixture".into(),
            level: 80,
        };
        let scope = crate::run_scope::RunScope::from_native(&session, &role, NOW, &clock).unwrap();
        Self {
            session,
            cancel,
            source,
            destination,
            store,
            revision: saved.revision,
            admission,
            role,
            scope,
            clock,
            actor,
            peer,
            queue_ready: Some(ready_receive),
            queue_release: Some(release_send),
        }
    }
    pub(crate) fn identity(&self) -> String {
        crate::spending::identity("fixture", "gjx", 7, "ns_300").unwrap()
    }
    pub(crate) fn journal(&self) -> Journal {
        Journal::new(
            &self
                .source
                .path()
                .canonicalize()
                .unwrap()
                .join("diamond_spending.sqlite3"),
            &self.identity(),
        )
        .unwrap()
    }
    pub(crate) fn db(&self) -> rusqlite::Connection {
        rusqlite::Connection::open(self.source.path().join("diamond_spending.sqlite3")).unwrap()
    }
    pub(crate) fn sweep_states(&self) -> Vec<String> {
        let db = self.db();
        let mut query = db
            .prepare("SELECT state FROM tower_sweeps ORDER BY rowid")
            .unwrap();
        let states = query
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        states
    }
    pub(crate) fn lock_exists(&self) -> bool {
        self.source
            .path()
            .join("tower_receipts")
            .read_dir()
            .is_ok_and(|entries| {
                entries
                    .filter_map(Result::ok)
                    .any(|entry| entry.path().extension().is_some_and(|ext| ext == "lock"))
            })
    }
    pub(crate) async fn original(&self) -> TowerSweep {
        TowerSweep::capture(
            &Codec::new(crate::PROTOCOL).unwrap(),
            &self.session,
            self.session.observe_tower(&self.cancel).await.unwrap(),
            self.scope.clone(),
            self.admission
                .tower_run("fixture", "gjx", &self.role)
                .unwrap(),
        )
        .unwrap()
    }
    pub(crate) async fn post(&self) -> (TowerObservation, NativeTime) {
        self.session
            .read_tower_set(&self.cancel)
            .await
            .unwrap()
            .into_parts()
    }
    pub(crate) fn drift(&self) {
        self.store.inject_external_change_for_test(self.revision.as_deref(),|document| {
            document["care"]["spending"]["reserve"]=json!(1001);
        }).unwrap();
    }
    pub(crate) async fn finish(self) -> Trace {
        self.session.close().await;
        self.actor.await.unwrap();
        let trace = self.peer.await.unwrap();
        assert!(self.destination.path().exists());
        trace
    }

    #[cfg(windows)]
    pub(crate) async fn arena_pending295(
        arena: Value,
    ) -> (tempfile::TempDir, tempfile::TempDir) {
        let h = Self::new_with_arena295(Case::Success, Some(row()), State::default(), Some(arena)).await;
        let journal = crate::economic::Journal::for_role(
            &h.source.path().canonicalize().unwrap().join("diamond_spending.sqlite3"),
            &crate::spending::identity("fixture", "gjx", 7, "ns_300").unwrap(), 7, "ns_300",
        ).unwrap();
        let mut permit = journal.reserve_tower_sweep(h.original().await).unwrap();
        let receipt = permit.send_once(&h.session, &h.cancel).await.unwrap();
        drop(receipt);
        assert_eq!(h.sweep_states(), ["attempted"]);
        drop(permit);
        drop(journal);
        h.session.close().await;
        h.actor.await.unwrap();
        let trace = h.peer.await.unwrap();
        assert_eq!(trace.mutations, [11324]);
        (h.source, h.destination)
    }
}

#[cfg(windows)]
#[tokio::test]
async fn closed_sweep_native_success_commits_once_and_never_adds_a_zero_debit() {
    let h = Harness::new(Case::Success, Some(row()), State::default()).await;
    let mut permit = h.journal().reserve_tower_sweep(h.original().await).unwrap();
    let receipt = permit.send_once(&h.session, &h.cancel).await.unwrap();
    assert!(permit.send_once(&h.session, &h.cancel).await.is_err());
    let (after, clock) = h.post().await;
    let publication = permit
        .publication(&h.session, &clock, &h.cancel)
        .await
        .unwrap();
    assert!(matches!(
        permit.finish(receipt, after, &publication),
        Ok(TowerSweepOutcome::Swept(_))
    ));
    assert_eq!(h.sweep_states(), vec!["confirmed"]);
    let entries: bool = h
        .db()
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='entries')",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert!(!entries);
    drop(publication);
    drop(permit);
    assert!(!h.lock_exists());
    assert_eq!(h.finish().await.mutations, vec![11324]);
}

#[cfg(windows)]
#[tokio::test]
async fn closed_sweep_native_ack0_requires_independent_unchanged_state() {
    let h = Harness::new(Case::Reject, Some(row()), State::default()).await;
    let mut permit = h.journal().reserve_tower_sweep(h.original().await).unwrap();
    let receipt = permit.send_once(&h.session, &h.cancel).await.unwrap();
    let (after, clock) = h.post().await;
    let publication = permit
        .publication(&h.session, &clock, &h.cancel)
        .await
        .unwrap();
    assert!(matches!(
        permit.finish(receipt, after, &publication),
        Ok(TowerSweepOutcome::Rejected)
    ));
    assert_eq!(h.sweep_states(), vec!["rejected"]);
    drop(publication);
    drop(permit);
    assert_eq!(h.finish().await.mutations, vec![11324]);
}

#[cfg(windows)]
#[tokio::test]
async fn closed_sweep_native_ack_only_wrong_counters_offsets_and_extra_ack_stay_unknown() {
    for case in [
        Case::AckOnly,
        Case::WrongDaily,
        Case::WrongQuota,
        Case::Offset,
        Case::RedOffset,
        Case::DoubleAck,
        Case::Evicted,
        Case::UnknownResult,
        Case::WrongMetadata,
        Case::FloorChange,
    ] {
        let h = Harness::new(case, Some(row()), State::default()).await;
        let journal = h.journal();
        let mut permit = journal.reserve_tower_sweep(h.original().await).unwrap();
        let receipt = permit.send_once(&h.session, &h.cancel).await.unwrap();
        let (after, clock) = h.post().await;
        let publication = permit
            .publication(&h.session, &clock, &h.cancel)
            .await
            .unwrap();
        assert!(
            permit.finish(receipt, after, &publication).is_err(),
            "{case:?}"
        );
        assert_eq!(h.sweep_states(), vec!["attempted"]);
        assert_eq!(
            journal.check_admission(crate::economic::Domain::Donation),
            Err(crate::economic::Error::Pending)
        );
        drop(publication);
        drop(permit);
        assert!(h.lock_exists());
        assert_eq!(h.finish().await.mutations, vec![11324]);
    }
}

#[cfg(windows)]
#[tokio::test]
async fn closed_sweep_native_queued_role_change_is_unsent_at_the_actual_actor_boundary() {
    let mut h = Harness::new(Case::QueuedRoleChange, Some(row()), State::default()).await;
    let mut permit = h.journal().reserve_tower_sweep(h.original().await).unwrap();
    let ready = h.queue_ready.take().unwrap();
    let release = h.queue_release.take().unwrap();
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    let values = json!({});
    let read = h.session.request(
        &codec,
        RequestSpec {
            command: 10905,
            expected: 10905,
            effect: Effect::ReadOnly,
            timeout: Duration::from_secs(6),
        },
        &values,
        &h.cancel,
    );
    let sent = async {
        ready.await.unwrap();
        let send = permit.send_once(&h.session, &h.cancel);
        tokio::pin!(send);
        tokio::select! {
            biased;
            result=&mut send => panic!("held real actor completed sweep before release: {}",result.is_ok()),
            _=tokio::task::yield_now()=>{}
        }
        release.send(()).unwrap();
        send.await
    };
    let (read, sent) = tokio::join!(read, sent);
    assert!(read.is_ok());
    assert!(sent.is_err());
    assert_eq!(h.sweep_states(), vec!["not_sent"]);
    drop(permit);
    let trace = h.finish().await;
    assert_eq!(trace.commands, vec![10905]);
    assert!(trace.mutations.is_empty());
}

#[cfg(windows)]
#[tokio::test]
async fn closed_sweep_native_foreign_actor_after_observation_cannot_settle_a_real_receipt() {
    let h = Harness::new(Case::Success, Some(row()), State::default()).await;
    let other = Harness::new(Case::Success, Some(row()), State::default()).await;
    let mut permit = h.journal().reserve_tower_sweep(h.original().await).unwrap();
    let receipt = permit.send_once(&h.session, &h.cancel).await.unwrap();
    let (_, clock) = h.post().await;
    let (foreign, _) = other.post().await;
    let publication = permit
        .publication(&h.session, &clock, &h.cancel)
        .await
        .unwrap();
    assert!(permit.finish(receipt, foreign, &publication).is_err());
    assert_eq!(h.sweep_states(), vec!["attempted"]);
    drop(publication);
    drop(permit);
    assert!(other.finish().await.mutations.is_empty());
    assert_eq!(h.finish().await.mutations, vec![11324]);
}

#[cfg(windows)]
#[tokio::test]
async fn closed_sweep_native_cancel_after_independent_reads_keeps_pending_at_publication() {
    let h = Harness::new(Case::Success, Some(row()), State::default()).await;
    let mut permit = h.journal().reserve_tower_sweep(h.original().await).unwrap();
    let receipt = permit.send_once(&h.session, &h.cancel).await.unwrap();
    let (after, clock) = h.post().await;
    let publication = permit
        .publication(&h.session, &clock, &h.cancel)
        .await
        .unwrap();
    h.cancel.cancel();
    assert!(permit.finish(receipt, after, &publication).is_err());
    assert_eq!(h.sweep_states(), vec!["attempted"]);
    drop(publication);
    drop(permit);
    assert!(h.lock_exists());
    assert_eq!(h.finish().await.mutations, vec![11324]);
}

#[cfg(windows)]
#[tokio::test]
async fn closed_sweep_native_disconnect_retains_attempted_without_replay() {
    let h = Harness::new(Case::Disconnect, Some(row()), State::default()).await;
    let mut permit = h.journal().reserve_tower_sweep(h.original().await).unwrap();
    assert!(permit.send_once(&h.session, &h.cancel).await.is_err());
    assert_eq!(h.sweep_states(), vec!["attempted"]);
    drop(permit);
    assert!(h.lock_exists());
    assert_eq!(h.finish().await.mutations, vec![11324]);
}

#[cfg(windows)]
#[tokio::test]
async fn closed_sweep_native_cancel_and_settings_drift_are_durably_unsent() {
    for drift in ["cancel", "protected", "source"] {
        let h = Harness::new(Case::Success, Some(row()), State::default()).await;
        let mut permit = h.journal().reserve_tower_sweep(h.original().await).unwrap();
        match drift {
            "protected" => h.drift(),
            "source" => std::fs::write(h.source.path().join("task_params.json"), b"{}").unwrap(),
            _ => h.cancel.cancel(),
        }
        assert!(permit.send_once(&h.session, &h.cancel).await.is_err());
        assert_eq!(h.sweep_states(), vec!["not_sent"]);
        drop(permit);
        assert!(h.finish().await.mutations.is_empty());
    }
}

#[cfg(windows)]
#[tokio::test]
async fn closed_sweep_readset_accepts_native_order_without_a_send10301_or_send10302() {
    let h = Harness::new(Case::Success, Some(row()), State::default()).await;
    let (observed, _) = h.post().await;
    assert!(observed
        .inspection(
            &Codec::new(crate::PROTOCOL).unwrap(),
            &h.role,
            crate::spending::server_day(NOW).unwrap()
        )
        .is_ok());
    let trace = h.finish().await;
    assert_eq!(trace.commands, vec![11320, 10400, 20030, 10300, 1199]);
    assert!(trace.mutations.is_empty());
}

#[cfg(windows)]
#[tokio::test]
async fn closed_sweep_readset_refuses_wallet_published_later_role_and_missing_native_quota() {
    for case in [Case::WalletRole, Case::NoQuota] {
        let h = Harness::new(case, Some(row()), State::default()).await;
        let (observed, _) = h.post().await;
        assert!(observed
            .inspection(
                &Codec::new(crate::PROTOCOL).unwrap(),
                &h.role,
                crate::spending::server_day(NOW).unwrap()
            )
            .is_err());
        let trace = h.finish().await;
        assert_eq!(trace.commands, vec![11320, 10400, 20030, 10300, 1199]);
        assert!(trace.mutations.is_empty());
    }
}

#[cfg(test)]
#[path = "tower_engine_boundary03_fixture.rs"]
#[rustfmt::skip]
pub(crate) mod boundary03_fixture;

#[cfg(test)]
#[path = "tower_engine_reservation04_fixture.rs"]
#[rustfmt::skip]
pub(crate) mod reservation04_fixture;

#[cfg(windows)]
impl Harness {
    pub(crate) fn session_for_public_batch_tests(&self) -> Session {
        Session {
            messages: self.session.messages.clone(),
            stop: self.session.stop.clone(),
            connected: self.session.connected.clone(),
            activity_epoch: self.session.activity_epoch.clone(),
            inventory_epoch: self.session.inventory_epoch.clone(),
            clock_sequence: self.session.clock_sequence.clone(),
            role_sequence: self.session.role_sequence.clone(),
            session_nonce: self.session.session_nonce,
            diagnostic: self.session.diagnostic.clone(),
        }
    }
}
