#![cfg(windows)]
use super::*;
#[path = "pass_fixture274.rs"]
pub(in crate::transport) mod pass_fixture274;
use crate::{
    battlepass::{Options as PassOptions, State as PassState},
    economic::Journal,
    economic_callers::ExecutionAdmission,
    legacy_admission::battlepass::{receipt_key, Entry},
    login::gateway::Role,
    pass_receipt_model::{self as stored, Progress, StoredTarget, Terminal},
    settings::Store,
};
use std::{collections::BTreeMap, fs, path::PathBuf, time::Instant as ReceiptInstant};
use tokio::{sync::Notify, task::JoinHandle};

const NOW: i64 = 1_793_621_877;
const WAIT: Duration = Duration::from_secs(20);
const ACCOUNT: &str = "executor07-loopback";
const LOCAL_ALIAS: &str = "executor07-local-alias";
const CHANNEL: &str = "gjx";
const MUTATIONS: &[u16] = &[24953, 29332, 29333, 29621, 29622, 25231];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Checkpoint {
    BeforeWire,
    AfterHandoff,
    AfterAckReceive,
    AfterAck,
    AfterState,
    BeforeClose,
    AfterClose,
}

type Hook = Box<dyn FnOnce(&mut Actor, &CancellationToken)>;
thread_local! {
    static HOOK: std::cell::RefCell<Option<(Checkpoint, Hook)>> =
        const { std::cell::RefCell::new(None) };
}

fn arm(point: Checkpoint, hook: Hook) {
    HOOK.with(|slot| {
        assert!(slot.borrow_mut().replace((point, hook)).is_none());
    });
}

fn clear_hook() {
    HOOK.with(|slot| *slot.borrow_mut() = None);
}

pub(super) fn checkpoint(actor: &mut Actor, point: Checkpoint, cancel: &CancellationToken) {
    let hook = HOOK.with(|slot| {
        let mut slot = slot.borrow_mut();
        if slot
            .as_ref()
            .is_some_and(|(expected, _)| *expected == point)
        {
            slot.take().map(|(_, hook)| hook)
        } else {
            None
        }
    });
    if let Some(hook) = hook {
        hook(actor, cancel);
    }
}

fn frame(command: u16, values: Value) -> Vec<u8> {
    let codec = Codec::bundled().unwrap();
    codec::frame(
        command,
        &codec::encode_fields(&codec.schema.recv[&command.to_string()], &values, 0).unwrap(),
    )
    .unwrap()
}

fn role_frame(rid: u32) -> Vec<u8> {
    frame(
        10301,
        json!({"rid":rid,"srv_id":"ns_300","name":"Fixture","lev":80}),
    )
}

async fn request(peer: &mut TcpStream) -> Option<(u16, Value)> {
    let size = match peer.read_u32().await {
        Ok(size) => size as usize,
        Err(error)
            if matches!(
                error.kind(),
                std::io::ErrorKind::UnexpectedEof | std::io::ErrorKind::ConnectionReset
            ) =>
        {
            return None;
        }
        Err(error) => panic!("executor loopback request: {error}"),
    };
    assert!((2..=MAX_BODY + 2).contains(&size));
    let command = peer.read_u16().await.unwrap();
    let mut body = vec![0; size - 2];
    peer.read_exact(&mut body).await.unwrap();
    let codec = Codec::bundled().unwrap();
    let mut consumed = 0;
    let value = codec::decode_fields(
        &codec.schema.send[&command.to_string()],
        &body,
        &mut consumed,
        0,
    )
    .unwrap();
    assert_eq!(consumed, body.len());
    Some((command, value))
}

fn role() -> Role {
    Role {
        rid: 7,
        server_id: "ns_300".into(),
        name: "Fixture".into(),
        level: 80,
    }
}

fn identity() -> String {
    crate::spending::identity(ACCOUNT, CHANNEL, 7, "ns_300").unwrap()
}

fn options() -> Value {
    json!({
        "claim":true,"meme_only":true,"unlock_profitable":false,
        "allow_meme_resources":false,"max_unlock_cost":200,"dry_run":false,"max_claim":50,
    })
}

struct OriginalFixture {
    source: tempfile::TempDir,
    _destination: tempfile::TempDir,
    store: Store,
    revision: Option<String>,
    admission: ExecutionAdmission,
    options: PassOptions,
}

impl OriginalFixture {
    fn new(row: Value) -> Self {
        let source = tempfile::tempdir().unwrap();
        let destination = tempfile::tempdir().unwrap();
        fs::write(
            source.path().join("task_params.json"),
            serde_json::to_vec(&json!({"battlepass":row})).unwrap(),
        )
        .unwrap();
        let mut care = crate::care::defaults();
        care["spending"]["reserve"] = json!(0);
        fs::write(
            source.path().join("unattended_settings.json"),
            serde_json::to_vec(&care).unwrap(),
        )
        .unwrap();
        // Preview must never create this original lock.
        fs::write(source.path().join("unattended.lock"), b"").unwrap();
        let store = Store::new(destination.path().join("settings.protected"));
        let saved = store.import_folder(None, source.path()).unwrap();
        let admission = ExecutionAdmission::load(
            &store,
            saved.revision.as_deref(),
            &destination.path().join("free-rewards-v1.sqlite3"),
        )
        .unwrap();
        Self {
            source,
            _destination: destination,
            store,
            revision: saved.revision,
            admission,
            options: PassOptions::parse(Some(&row)).unwrap(),
        }
    }

    fn journal(&self) -> Journal {
        Journal::new(
            &self.source.path().join("diamond_spending.sqlite3"),
            &identity(),
        )
        .unwrap()
    }

    fn sentinel(&self) -> PathBuf {
        self.source
            .path()
            .join("pass_unlock_receipts")
            .join(format!("{}.lock", receipt_key(7, "ns_300").unwrap()))
    }

    fn old_receipt(&self) -> PathBuf {
        self.sentinel().with_extension("json")
    }

    fn rows(&self) -> Vec<Row> {
        let path = self.source.path().join("diamond_spending.sqlite3");
        if !path.exists() {
            return vec![];
        }
        let db =
            rusqlite::Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
                .unwrap();
        let exists: i64 = db
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='battlepass_runs'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        if exists == 0 {
            return vec![];
        }
        let mut statement = db.prepare(
            "SELECT id,target_json,progress_json,state,confirmed_claims FROM battlepass_runs ORDER BY rowid",
        ).unwrap();
        statement
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, usize>(4)?,
                ))
            })
            .unwrap()
            .map(|row| {
                let (id, target_raw, progress_raw, state, claims) = row.unwrap();
                assert!(!id.is_empty());
                let target: StoredTarget = stored::decode(&target_raw).unwrap();
                let progress: Progress = stored::decode(&progress_raw).unwrap();
                progress.validate(&target).unwrap();
                Row {
                    progress_raw,
                    target,
                    progress,
                    state,
                    claims,
                }
            })
            .collect()
    }

    fn budget_rows(&self) -> Vec<(u64, Option<u64>, u64, String)> {
        let path = self.source.path().join("diamond_spending.sqlite3");
        if !path.exists() {
            return vec![];
        }
        let db =
            rusqlite::Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
                .unwrap();
        let exists: i64 = db
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='entries'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        if exists == 0 {
            return vec![];
        }
        let mut statement = db
            .prepare("SELECT reserved,spent,income,state FROM entries ORDER BY rowid")
            .unwrap();
        statement
            .query_map([], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
            })
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap()
    }

    fn assert_pending(&self) {
        assert!(self.journal().pass_pending().unwrap());
        assert!(self.journal().pass_preflight(7, "ns_300").is_err());
        let gate = crate::spending::Gate::new(
            &self.source.path().join("diamond_spending.sqlite3"),
            ACCOUNT,
            CHANNEL,
            7,
            "ns_300",
            crate::spending::Policy::default(),
        )
        .unwrap();
        assert!(matches!(
            gate.begin("tower", 20, 10_000, NOW, Default::default()),
            Err(crate::spending::Error::Pending)
        ));
        assert!(self.sentinel().exists());
    }
}

struct Row {
    progress_raw: String,
    target: StoredTarget,
    progress: Progress,
    state: String,
    claims: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Profile {
    Empty,
    FourEarned,
    MemeOwned,
    MemeBoth,
    MemeTwo,
    HolidayPaid,
    MemePaid,
    UnprofitableHoliday,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fault {
    None,
    NegativeAck,
    MissingAck,
    MissingAckCancelled,
    DuplicateAck,
    PartialReply,
    Disconnect,
    AssetsAfterClaim,
    MissingDelivery,
    RoleBeforeAction,
    DayBeforeAction,
    RevisionBeforeAction,
    SecondClaimDisconnect,
    Clock15DelayedAck,
    Clock15TwoSecondAck,
    Clock15RoleAtRefresh,
    Clock15DayAtRefresh,
    Clock15FrozenAtRefresh,
}

#[derive(Clone, Copy)]
struct Plan {
    profile: Profile,
    fault: Fault,
    gold: u32,
    red: u32,
    lifetime: u32,
}

impl Plan {
    fn new(profile: Profile) -> Self {
        Self {
            profile,
            fault: Fault::None,
            gold: 5000,
            red: 200,
            lifetime: 600,
        }
    }
}

fn native_states(profile: Profile, lifetime: u32) -> BTreeMap<u16, PassState> {
    let (rules, _) = stored::rules().unwrap();
    let mut raw = BTreeMap::from([
        (
            24952,
            json!({
                "period":0,"cur_day":3,"end_time":NOW + i64::from(lifetime),"lev":0,
                "rmb_status":0,"win_count":11,"list":[],
            }),
        ),
        (
            29331,
            json!({
                "group_id":0,"end_time":lifetime,"activity":0,"junior_status":0,
                "senior_status":0,"reward_list":[],
            }),
        ),
        (
            29620,
            json!({
                "end_time":lifetime,"activity":0,"junior_status":0,
                "senior_status":0,"reward_list":[],
            }),
        ),
        (25219, json!({"recruit_list":[]})),
    ]);
    if profile == Profile::FourEarned {
        raw.insert(
            24952,
            json!({
                "period":1,"cur_day":3,"end_time":NOW + i64::from(lifetime),"lev":1,
                "rmb_status":0,"win_count":11,"list":[],
            }),
        );
        raw.insert(
            29331,
            json!({
                "group_id":1,"end_time":lifetime,"activity":60,"junior_status":1,
                "senior_status":0,"reward_list":[],
            }),
        );
        raw.insert(
            25219,
            json!({"recruit_list":[{
                "group_id":1,"free_times":2,"reset_time":9000,"baodi_count":7,
                "lucky_holy_eqm":[{"pos":2,"lucky_holy_eqm":1234}],
                "all_award_count":40,"do_awards":[],"day_count":8,"is_open":1,
            }]}),
        );
    }
    if matches!(
        profile,
        Profile::FourEarned
            | Profile::MemeOwned
            | Profile::MemeBoth
            | Profile::MemeTwo
            | Profile::MemePaid
    ) {
        let reward_list = if profile == Profile::MemeTwo {
            json!([
                {"reward_id":1,"status1":0,"status2":0},
                {"reward_id":2,"status1":0,"status2":0},
            ])
        } else {
            json!([{"reward_id":1,"status1":0,"status2":0}])
        };
        raw.insert(
            29620,
            json!({
                "end_time":lifetime,"activity":if profile == Profile::MemeTwo {180} else {80},
                "junior_status":u8::from(profile != Profile::MemePaid),
                "senior_status":u8::from(profile == Profile::MemeBoth),
                "reward_list":reward_list,
            }),
        );
    }
    if matches!(profile, Profile::HolidayPaid | Profile::UnprofitableHoliday) {
        raw.insert(
            29331,
            json!({
                "group_id":if profile == Profile::HolidayPaid {1} else {44},
                "end_time":lifetime,"activity":if profile == Profile::HolidayPaid {60} else {50},
                "junior_status":0,"senior_status":u8::from(profile == Profile::HolidayPaid),
                "reward_list":[{"reward_id":1,"status1":0,"status2":0}],
            }),
        );
    }
    raw.into_iter()
        .map(|(query, value)| (query, PassState::parse(query, value, &rules).unwrap()))
        .collect()
}

#[derive(Default)]
struct Trace {
    commands: Vec<u16>,
    values: Vec<(u16, Value)>,
    signatures: usize,
}

struct Peer {
    stop: CancellationToken,
    first_claim: Arc<Notify>,
    handle: JoinHandle<Trace>,
}

impl Peer {
    async fn finish(self) -> Trace {
        self.stop.cancel();
        tokio::time::timeout(WAIT, self.handle)
            .await
            .unwrap()
            .unwrap()
    }
}

fn peer(
    mut socket: TcpStream,
    plan: Plan,
    options: PassOptions,
    signature_offset: usize,
    store: Store,
    revision: Option<String>,
) -> Peer {
    let stop = CancellationToken::new();
    let finished = stop.clone();
    let first_claim = Arc::new(Notify::new());
    let notify = first_claim.clone();
    let handle = tokio::spawn(async move {
        let (rules, _) = stored::rules().unwrap();
        let mut states = native_states(plan.profile, plan.lifetime);
        let started = ReceiptInstant::now();
        let mut gold = u64::from(plan.gold);
        let mut red = u64::from(plan.red);
        let mut items = BTreeMap::<u32, u64>::new();
        let mut trace = Trace::default();
        let mut first_state = true;
        let mut claims = 0usize;
        loop {
            let incoming = tokio::select! {
                biased;
                _ = finished.cancelled() => break,
                incoming = tokio::time::timeout(WAIT, request(&mut socket)) => incoming.unwrap(),
            };
            let Some((command, values)) = incoming else {
                break;
            };
            if command == 1197 {
                crate::transport::battlepass_observation::receipts::shared25231::signature_peer_received_r3(&values);
                trace.signatures += 1;
                assert_eq!(values["idx"], signature_offset + trace.signatures);
                assert_eq!(values["sign"].as_str().unwrap().len(), 32);
                continue;
            }
            trace.commands.push(command);
            trace.values.push((command, values.clone()));
            let now = NOW + started.elapsed().as_secs() as i64;
            let mut response = match command {
                10400=>frame(10400,json!({"quest_list":crate::tasks::daily_task_ids().into_iter().map(|id|json!({"id":id,"finish":2,"accept_time":NOW,"progress":[]})).collect::<Vec<_>>()})),
                20300=>frame(20300,json!({"activity_box":[{"activity":25},{"activity":50},{"activity":75},{"activity":100}]})),
                10924=>frame(10924,json!({})),

                1199 => {
                    assert_eq!(values, json!({}));
                    let time = match plan.fault {
                        Fault::Clock15DayAtRefresh => NOW + 86400,
                        Fault::Clock15FrozenAtRefresh => NOW,
                        _ => now,
                    };
                    let mut response = frame(1199, json!({"time":time}));
                    if plan.fault == Fault::Clock15RoleAtRefresh {
                        response.extend(role_frame(8));
                    }
                    response
                }
                24952 | 29331 | 29620 | 25219 => {
                    assert_eq!(values, json!({}));
                    let mut value = states[&command].value().clone();
                    if matches!(command, 29331 | 29620) {
                        value["end_time"] = json!(plan
                            .lifetime
                            .saturating_sub(started.elapsed().as_secs() as u32,));
                        states.insert(
                            command,
                            PassState::parse(command, value.clone(), &rules).unwrap(),
                        );
                    }
                    let mut response = frame(command, value);
                    if first_state {
                        first_state = false;
                        match plan.fault {
                            Fault::RoleBeforeAction => response.extend(role_frame(8)),
                            Fault::DayBeforeAction => {
                                response.extend(frame(1199, json!({"time":NOW + 86400})))
                            }
                            Fault::RevisionBeforeAction => {
                                let saved = store
                                    .save_task(
                                        revision.as_deref(),
                                        "battlepass",
                                        json!({"claim":false}),
                                    )
                                    .unwrap();
                                assert_ne!(saved.revision, revision);
                                assert_eq!(saved.params["battlepass"]["claim"], false);
                            }
                            _ => {}
                        }
                    }
                    response
                }
                10300 => {
                    assert_eq!(values, json!({}));
                    if plan.fault == Fault::AssetsAfterClaim && claims > 0 {
                        codec::frame(10302, &[1]).unwrap()
                    } else {
                        frame(
                            10302,
                            json!({
                                "lev":80,"activity":120,"gold":gold,"red_gold":red,"coin":90000,
                            }),
                        )
                    }
                }
                10500..=10503 => {
                    assert_eq!(values, json!({}));
                    let item_list = if command == 10500 {
                        items
                            .iter()
                            .enumerate()
                            .map(|(index, (&bid, &amount))| {
                                json!({
                                    "id":index + 10,"base_id":bid,"quantity":amount,
                                })
                            })
                            .collect::<Vec<_>>()
                    } else {
                        vec![]
                    };
                    frame(
                        command,
                        json!({"volume":100,"open_times":0,"item_list":item_list}),
                    )
                }
                24953 | 29332 | 29333 | 29621 | 29622 | 25231 => {
                    let query = match command {
                        24953 => 24952,
                        29332 | 29333 => 29331,
                        29621 | 29622 => 29620,
                        25231 => 25219,
                        _ => unreachable!(),
                    };
                    let current = states[&query].clone();
                    let activate = matches!(command, 29332 | 29621);
                    let action = if activate {
                        let plan = battlepass::plan_unlock(
                            &current,
                            &rules,
                            &options,
                            options.max_claim,
                            now as u64,
                        )
                        .unwrap()
                        .expect("the actual junior plan must admit this activation");
                        let cost = u64::from(plan.cost);
                        let from_gold = gold.min(cost);
                        gold -= from_gold;
                        red = red.checked_sub(cost - from_gold).unwrap();
                        plan.activation.unwrap()
                    } else {
                        let action = current
                            .ready(&rules, now as u64)
                            .unwrap()
                            .into_iter()
                            .find(|action| {
                                action.command() == command && action.values() == &values
                            })
                            .expect("the actual domain must admit the exact native claim");
                        if matches!(query, 29331 | 29620) {
                            let claim_plan = battlepass::plan_claim(
                                &current,
                                &rules,
                                &options,
                                options.max_claim,
                                now as u64,
                            )
                            .unwrap()
                            .unwrap();
                            let track = claim_plan
                                .tracks
                                .iter()
                                .find(|track| track.reward_id == action.identity().reward_id)
                                .unwrap();
                            if plan.fault != Fault::MissingDelivery {
                                for (&bid, &amount) in &track.items {
                                    if bid == 3 {
                                        gold += amount;
                                    } else {
                                        assert!(
                                            rules.asset_field(bid).is_none(),
                                            "this fixture keeps non-diamond rewards in native bags"
                                        );
                                        *items.entry(bid).or_default() += amount;
                                    }
                                }
                            }
                        }
                        claims += 1;
                        notify.notify_one();
                        action
                    };
                    assert_eq!(action.command(), command);
                    assert_eq!(action.values(), &values);
                    if plan.fault == Fault::SecondClaimDisconnect && claims == 2 {
                        break;
                    }
                    if matches!(plan.fault, Fault::Disconnect) {
                        break;
                    }
                    if matches!(plan.fault, Fault::MissingAck | Fault::MissingAckCancelled) {
                        continue;
                    }
                    if plan.fault == Fault::PartialReply {
                        let ack = frame(command, json!({"flag":1,"msg":"partial"}));
                        socket.write_all(&ack[..ack.len() - 1]).await.unwrap();
                        break;
                    }
                    if plan.fault != Fault::NegativeAck {
                        states.insert(query, current.expected_after(&action, &rules).unwrap());
                    }
                    let mut ack = frame(
                        command,
                        json!({
                            "flag":u8::from(plan.fault != Fault::NegativeAck),"msg":"loopback native ACK",
                        }),
                    );
                    if plan.fault == Fault::Clock15DelayedAck && claims == 1 {
                        tokio::time::sleep(Duration::from_millis(1100)).await;
                    }
                    if plan.fault == Fault::Clock15TwoSecondAck && claims == 1 {
                        tokio::time::sleep(Duration::from_millis(2100)).await;
                    }
                    if plan.fault == Fault::DuplicateAck {
                        ack.extend(frame(command, json!({"flag":1,"msg":"duplicate"})));
                    }
                    ack
                }
                _ => panic!("unexpected executor command {command}"),
            };
            if socket.write_all(&response).await.is_err() {
                break;
            }
            response.clear();
        }
        trace
    });
    Peer {
        stop,
        first_claim,
        handle,
    }
}

struct Run {
    summary: Result<ResultSummary, String>,
    trace: Trace,
    sentinel: Option<Vec<u8>>,
}

impl Run {
    fn result(&self) -> &ResultSummary {
        self.summary.as_ref().unwrap()
    }
    fn writes(&self) -> Vec<u16> {
        self.trace
            .commands
            .iter()
            .copied()
            .filter(|command| MUTATIONS.contains(command))
            .collect()
    }
}

async fn seeded() -> (Session, Actor, TcpStream, RunScope) {
    let (session, mut actor, mut socket, scope, _) = close_diagnostic_tests::seeded_actor().await;
    actor.heartbeat_interval = Duration::from_secs(3600);
    socket
        .write_all(&frame(
            10350,
            json!({"holiday_assets":[{"id":991001,"val":10}]}),
        ))
        .await
        .unwrap();
    tokio::time::timeout(WAIT, actor.stream.readable())
        .await
        .unwrap()
        .unwrap();
    actor.drain_scope_input().unwrap();
    (session, actor, socket, scope)
}

async fn run(original: &OriginalFixture, entry: Entry, plan: Plan) -> Run {
    let (session, actor, socket, scope) = seeded().await;
    let clock = actor
        .native_clock
        .as_ref()
        .unwrap()
        .observation(actor.session_nonce)
        .unwrap();
    let admission = original.admission.battlepass_run_origin(
        ACCOUNT,
        CHANNEL,
        &role(),
        &session,
        &scope,
        &clock,
        entry,
    );
    let admission = match admission {
        Ok(admission) => admission,
        Err(error) => {
            clear_hook();
            return Run {
                summary: Err(error),
                trace: Trace::default(),
                sentinel: None,
            };
        }
    };
    let sentinel = original
        .sentinel()
        .exists()
        .then(|| fs::read(original.sentinel()).unwrap());
    let server = peer(
        socket,
        plan,
        original.options.clone(),
        actor.index as usize,
        original.store.clone(),
        original.revision.clone(),
    );
    let actor = tokio::spawn(actor.run());
    let cancel = CancellationToken::new();
    let operation = session.run_battlepass(admission, &cancel);
    tokio::pin!(operation);
    let summary = if plan.fault == Fault::MissingAckCancelled {
        tokio::select! {
            biased;
            result = &mut operation => result,
            _ = server.first_claim.notified() => {
                cancel.cancel();
                operation.await
            },
        }
    } else {
        operation.await
    };
    session.close().await;
    tokio::time::timeout(WAIT, actor).await.unwrap().unwrap();
    let trace = server.finish().await;
    clear_hook();
    Run {
        summary,
        trace,
        sentinel,
    }
}

fn assert_unknown(original: &OriginalFixture, result: &Run, known: usize) {
    assert_eq!(
        result.result().kind,
        Kind::Failed,
        "{}",
        result.result().detail
    );
    assert_eq!(result.result().done, known);
    let rows = original.rows();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].claims, known);
    assert!(rows[0].progress.pending());
    assert!(!rows[0].progress.unknown.is_empty());
    original.assert_pending();
    assert_eq!(
        fs::read(original.sentinel()).unwrap(),
        result.sentinel.as_ref().unwrap().as_slice()
    );
}

#[tokio::test]
async fn session_four_original_earned_families_close_without_budget_debits() {
    let mut row = options();
    row["meme_only"] = json!(false);
    let original = OriginalFixture::new(row);
    let result = run(&original, Entry::Canonical, Plan::new(Profile::FourEarned)).await;
    assert_eq!(
        result.result().kind,
        Kind::Completed,
        "{}",
        result.result().detail
    );
    assert_eq!(result.result().done, 4);
    assert_eq!(result.writes(), [24953, 29333, 29622, 25231]);
    let rows = original.rows();
    assert_eq!(rows.len(), 4);
    assert!(rows.iter().all(|row| row.claims == 1
        && !row.progress.pending()
        && row.progress.native_close.is_some()));
    assert_eq!(
        rows.iter()
            .filter(|row| row.state == "native_confirmed")
            .count(),
        2
    );
    assert_eq!(
        rows.iter().filter(|row| row.state == "confirmed").count(),
        2
    );
    assert!(original.budget_rows().is_empty());
    assert!(!original.sentinel().exists());
}

async fn run_public(original: &OriginalFixture, plan: Plan) -> (crate::tasks::Batch, Value, Trace) {
    let (session, actor, socket, _) = seeded().await;
    let server = peer(
        socket,
        plan,
        original.options.clone(),
        actor.index as usize,
        original.store.clone(),
        original.revision.clone(),
    );
    let actor = tokio::spawn(actor.run());
    let (batch, history) = crate::login::service::LoginService::battlepass_public40_fixture(
        session,
        original.admission.clone(),
        original._destination.path(),
        ACCOUNT,
    )
    .await;
    tokio::time::timeout(WAIT, actor).await.unwrap().unwrap();
    let trace = server.finish().await;
    (batch, history, trace)
}

fn local_pass_workspace(row: Value, care: Option<Value>) -> tempfile::TempDir {
    use crate::{accounts::{Binding, NewAccount, Store as AccountStore}, login::Channel};
    let destination = tempfile::tempdir().unwrap();
    let root = destination.path();
    let settings = Store::new(root.join("settings-v1.protected"));
    let initial = settings.create_local_workspace(None).unwrap();
    let saved = settings.save_task(initial.revision.as_deref(), "battlepass", row).unwrap();
    if let Some(care) = care {
        settings.save_care(saved.revision.as_deref(), None, care).unwrap();
    }
    let accounts = AccountStore::new(root.join("accounts-v1.json"));
    let mut revision = None;
    for account in [ACCOUNT, LOCAL_ALIAS] {
        let mut row = NewAccount::temporary(account.into(), "fixture-password".into(), Channel::Gjx);
        row.binding = Some(Binding { rid: 7, server_id: "ns_300".into(), name: "Fixture".into() });
        revision = accounts.add(revision.as_deref(), row).unwrap().revision;
    }
    destination
}

async fn run_local_pass(
    root: &std::path::Path,
    account: &str,
    plan: Plan,
) -> (Result<crate::tasks::Batch, String>, Trace) {
    use crate::accounts::Store as AccountStore;
    let store = Store::new(root.join("settings-v1.protected"));
    let revision = store.snapshot().unwrap().revision;
    let admission = ExecutionAdmission::load(
        &store, revision.as_deref(), &root.join("free-rewards-v1.sqlite3"),
    ).unwrap();
    let options = admission.battlepass_options().unwrap();
    let accounts = AccountStore::new(root.join("accounts-v1.json"));
    let saved = accounts.snapshot().unwrap();
    let id = saved.accounts.iter().find(|row| row.account == account).unwrap().id.clone();
    let selection = accounts.select_batch(saved.revision.as_deref(), std::slice::from_ref(&id)).unwrap();
    let guard = selection.guard_for(&id).unwrap().unwrap();
    let (session, actor, socket, _) = seeded().await;
    let server = peer(socket, plan, options, actor.index as usize, store, revision);
    let actor = tokio::spawn(actor.run());
    let batch = crate::login::service::LoginService::battlepass_local_fixture(
        session, admission, root, account, guard,
    ).await;
    tokio::time::timeout(WAIT, actor).await.unwrap().unwrap();
    let trace = server.finish().await;
    assert!(!root.join("legacy/task_params.json").exists());
    assert!(!root.join("diamond_spending.sqlite3").exists());
    (batch, trace)
}

fn local_pass_writes(trace: &Trace) -> Vec<u16> {
    trace.commands.iter().copied().filter(|cmd| MUTATIONS.contains(cmd)).collect()
}

#[tokio::test]
async fn battlepass_local_workspace_claims_the_four_saved_earned_families() {
    let mut row = options();
    row["meme_only"] = json!(false);
    let root = local_pass_workspace(row, None);
    let (batch, trace) = run_local_pass(root.path(), ACCOUNT, Plan::new(Profile::FourEarned)).await;
    let batch = batch.unwrap();
    let result = &batch.results[0];
    assert_eq!((result.kind.clone(), result.done), (Kind::Completed, 4), "{}", result.detail);
    assert_eq!(local_pass_writes(&trace), [24953, 29333, 29622, 25231]);
    let db = rusqlite::Connection::open_with_flags(
        root.path().join("legacy/diamond_spending.sqlite3"), rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    ).unwrap();
    let closed: (i64, i64, i64) = db.query_row(
        "SELECT SUM(confirmed_claims), SUM(state='confirmed'), SUM(state='native_confirmed') FROM battlepass_runs",
        [], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    ).unwrap();
    assert_eq!(closed, (4, 2, 2));
}

#[tokio::test]
async fn battlepass_local_workspace_keeps_unknown_after_role_alias_changes() {
    let root = local_pass_workspace(options(), None);
    let mut plan = Plan::new(Profile::MemeOwned);
    plan.fault = Fault::Disconnect;
    let (_, trace) = run_local_pass(root.path(), ACCOUNT, plan).await;
    assert_eq!(local_pass_writes(&trace), [29622]);
    let path = root.path().join("legacy/diamond_spending.sqlite3");
    let journal = Journal::for_role(&path, &identity(), 7, "ns_300").unwrap();
    assert!(journal.pass_preflight(7, "ns_300").is_err());
    let before = fs::read(&path).unwrap();
    let (batch, trace) = run_local_pass(root.path(), LOCAL_ALIAS, Plan::new(Profile::MemeOwned)).await;
    assert!(batch.as_ref().map_or(true, |batch| batch.results.iter().all(|row| row.done == 0)));
    assert!(local_pass_writes(&trace).is_empty());
    assert_eq!(fs::read(&path).unwrap(), before);
}

#[tokio::test]
async fn battlepass_local_workspace_only_unlocks_with_a_saved_cap_and_policy() {
    let mut row = options();
    row["meme_only"] = json!(false);
    row["unlock_profitable"] = json!(true);
    let mut care = crate::care::defaults();
    care["spending"]["reserve"] = json!(0);
    for (saved, budget) in [(json!({}), Some(care.clone())), (row.clone(), None)] {
        let unpaid = local_pass_workspace(saved, budget);
        let (batch, trace) = run_local_pass(unpaid.path(), ACCOUNT, Plan::new(Profile::HolidayPaid)).await;
        let batch = batch.unwrap();
        assert_eq!((batch.results[0].kind.clone(), batch.results[0].done), (Kind::Completed, 1));
        assert_eq!(local_pass_writes(&trace), [29333]);
        let db = rusqlite::Connection::open_with_flags(
            unpaid.path().join("legacy/diamond_spending.sqlite3"), rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        ).unwrap();
        let tables: i64 = db.query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='entries'",
            [], |row| row.get(0),
        ).unwrap();
        if tables != 0 {
            assert_eq!(db.query_row("SELECT COUNT(*) FROM entries", [], |row| row.get::<_, i64>(0)).unwrap(), 0);
        }
    }
    let root = local_pass_workspace(row, Some(care));
    let (batch, trace) = run_local_pass(root.path(), ACCOUNT, Plan::new(Profile::HolidayPaid)).await;
    let batch = batch.unwrap();
    let result = &batch.results[0];
    assert_eq!((result.kind.clone(), result.done), (Kind::Completed, 1), "{}", result.detail);
    assert_eq!(local_pass_writes(&trace), [29332, 29333]);
    let db = rusqlite::Connection::open_with_flags(
        root.path().join("legacy/diamond_spending.sqlite3"), rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    ).unwrap();
    let paid: (u64, u64, String) = db.query_row(
        "SELECT reserved, spent, state FROM entries WHERE category='pass'", [],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    ).unwrap();
    assert_eq!(paid, (100, 100, "confirmed".into()));
}

#[tokio::test]
async fn public40_single_session_routes_four_families_and_persists_confirmed_results() {
    let mut row = options();
    row["meme_only"] = json!(false);
    let original = OriginalFixture::new(row);
    let (batch, history, trace) = run_public(&original, Plan::new(Profile::FourEarned)).await;
    assert!(batch.stop_reason.is_none(), "{:?}", batch.stop_reason);
    assert!(batch.remaining.is_empty());
    assert!(batch.resources.is_some());
    assert_eq!(batch.results.len(), 1);
    assert_eq!(
        batch.results[0].kind,
        Kind::Completed,
        "{}",
        batch.results[0].detail
    );
    assert_eq!(batch.results[0].done, 4);
    let writes: Vec<_> = trace
        .commands
        .into_iter()
        .filter(|command| MUTATIONS.contains(command))
        .collect();
    assert_eq!(writes, [24953, 29333, 29622, 25231]);
    assert_eq!(original.rows().len(), 4);
    assert!(original.budget_rows().is_empty());
    assert_eq!(history["rows"][0]["results"][0]["task"], "battlepass");
    assert_eq!(history["rows"][0]["results"][0]["done"], 4);
    assert!(batch.history_id.is_some() && batch.history_error.is_none());
    assert!(!original
        ._destination
        .path()
        .join("diamond_spending.sqlite3")
        .exists());
    assert!(!original.sentinel().exists());
}

#[tokio::test]
async fn public40_preview_false_and_zero_still_query_selected_families_without_receipts() {
    for (key, value) in [
        ("claim", json!(false)),
        ("dry_run", json!(true)),
        ("max_claim", json!(0)),
    ] {
        let mut row = options();
        row["meme_only"] = json!(false);
        row[key] = value;
        let original = OriginalFixture::new(row);
        let (batch, history, trace) = run_public(&original, Plan::new(Profile::FourEarned)).await;
        assert!(batch.stop_reason.is_none(), "{:?}", batch.stop_reason);
        assert!(batch.remaining.is_empty() && batch.resources.is_some());
        assert_eq!(batch.results[0].kind, Kind::Queried);
        assert_eq!(batch.results[0].done, 0);
        assert!(trace
            .commands
            .iter()
            .all(|command| !MUTATIONS.contains(command)));
        for query in [24952, 29331, 29620, 25219] {
            assert!(trace.commands.contains(&query));
        }
        assert!(original.rows().is_empty() && original.budget_rows().is_empty());
        assert!(!original.sentinel().exists());
        assert_eq!(history["rows"][0]["results"][0]["kind"], "queried");
    }
}

#[tokio::test]
async fn public40_profitable_junior_preserves_original_spending_and_attributed_history() {
    let mut row = options();
    row["meme_only"] = json!(false);
    row["unlock_profitable"] = json!(true);
    let original = OriginalFixture::new(row);
    let (batch, history, trace) = run_public(&original, Plan::new(Profile::HolidayPaid)).await;
    assert!(batch.stop_reason.is_none(), "{:?}", batch.stop_reason);
    assert_eq!(
        batch.results[0].kind,
        Kind::Completed,
        "{}",
        batch.results[0].detail
    );
    assert_eq!(batch.results[0].done, 1);
    let writes: Vec<_> = trace
        .commands
        .into_iter()
        .filter(|command| MUTATIONS.contains(command))
        .collect();
    assert_eq!(writes, [29332, 29333]);
    assert_eq!(
        original.budget_rows(),
        [(100, Some(100), 200, "confirmed".into())]
    );
    assert_eq!(history["rows"][0]["results"][0]["done"], 1);
    assert_eq!(
        history["rows"][0]["results"][0]["observations"],
        serde_json::to_value(&batch.results[0].observations).unwrap()
    );
    assert!(!original.sentinel().exists());
}

#[tokio::test]
async fn public40_unknown_claim_stops_tail_and_remains_blocked_after_settings_reload() {
    let original = OriginalFixture::new(options());
    let mut plan = Plan::new(Profile::MemeOwned);
    plan.fault = Fault::Disconnect;
    let (batch, history, trace) = run_public(&original, plan).await;
    assert!(batch.stop_reason.is_some());
    assert_eq!(batch.remaining, ["resources"]);
    assert!(batch.resources.is_none());
    assert_eq!(batch.results[0].kind, Kind::Failed);
    assert_eq!(batch.results[0].done, 0);
    assert_eq!(
        trace
            .commands
            .iter()
            .filter(|command| MUTATIONS.contains(command))
            .count(),
        1
    );
    assert_eq!(history["rows"][0]["results"][0]["kind"], "failed");
    original.assert_pending();
    let saved = original.store.snapshot().unwrap();
    let fresh = ExecutionAdmission::load(
        &original.store,
        saved.revision.as_deref(),
        &original._destination.path().join("free-rewards-v1.sqlite3"),
    )
    .unwrap();
    assert!(fresh
        .battlepass_public_preflight(ACCOUNT, CHANNEL, 7, "ns_300")
        .is_err());
    assert_eq!(original.rows().len(), 1);
}

#[test]
fn diagnostic_four_family_parallel_read_predicates() {
    let handles: Vec<_> = (0..4)
        .map(|index| {
            std::thread::Builder::new()
                .name(format!("pass-read-predicate-{index}"))
                .spawn(session_four_original_earned_families_close_without_budget_debits)
                .unwrap()
        })
        .collect();
    let failed: usize = handles
        .into_iter()
        .map(|handle| usize::from(handle.join().is_err()))
        .sum();
    assert_eq!(
        failed, 0,
        "one or more original four-family assertions failed"
    );
}

#[tokio::test]
async fn clock15_before_wire_aged_nine_seconds_then_delayed_ack_keeps_four_exact_closes() {
    arm(
        Checkpoint::BeforeWire,
        Box::new(|actor, _| {
            let sampled = actor.native_clock.as_ref().unwrap().sampled_at_for_test();
            let age = sampled.elapsed();
            std::thread::sleep(Duration::from_millis(9200).saturating_sub(age));
        }),
    );
    let mut row = options();
    row["meme_only"] = json!(false);
    let original = OriginalFixture::new(row);
    let mut plan = Plan::new(Profile::FourEarned);
    plan.fault = Fault::Clock15DelayedAck;
    let result = run(&original, Entry::Canonical, plan).await;
    assert_eq!(
        result.result().kind,
        Kind::Completed,
        "{}",
        serde_json::to_string(result.result()).unwrap()
    );
    assert_eq!(result.result().done, 4);
    assert_eq!(result.writes(), [24953, 29333, 29622, 25231]);
    let rows = original.rows();
    assert_eq!(rows.len(), 4);
    assert!(rows.iter().all(|row| row.claims == 1
        && !row.progress.pending()
        && row.progress.native_close.is_some()));
    assert!(original.budget_rows().is_empty());
    assert!(!original.sentinel().exists());
}

#[tokio::test]
async fn clock15_after_handoff_expiry_still_preserves_unknown_without_refresh_or_replay() {
    arm(
        Checkpoint::AfterHandoff,
        Box::new(|actor, _| {
            let age = actor
                .native_clock
                .as_ref()
                .unwrap()
                .sampled_at_for_test()
                .elapsed();
            std::thread::sleep(Duration::from_millis(9200).saturating_sub(age));
        }),
    );
    let mut row = options();
    row["meme_only"] = json!(false);
    let original = OriginalFixture::new(row);
    let mut plan = Plan::new(Profile::FourEarned);
    plan.fault = Fault::Clock15DelayedAck;
    let result = run(&original, Entry::Canonical, plan).await;
    assert_unknown(&original, &result, 0);
    assert_eq!(result.writes(), [24953]);
    let first_write = result
        .trace
        .commands
        .iter()
        .position(|cmd| *cmd == 24953)
        .unwrap();
    assert!(!result.trace.commands[first_write..].contains(&1199));
}

#[tokio::test]
async fn clock15_wire_headroom_covers_ack_latency_without_reusing_eight_second_sample() {
    arm(
        Checkpoint::BeforeWire,
        Box::new(|actor, _| {
            let age = actor
                .native_clock
                .as_ref()
                .unwrap()
                .sampled_at_for_test()
                .elapsed();
            std::thread::sleep(Duration::from_millis(8200).saturating_sub(age));
        }),
    );
    let mut row = options();
    row["meme_only"] = json!(false);
    let original = OriginalFixture::new(row);
    let mut plan = Plan::new(Profile::FourEarned);
    plan.fault = Fault::Clock15TwoSecondAck;
    let result = run(&original, Entry::Canonical, plan).await;
    assert_eq!(
        result.result().kind,
        Kind::Completed,
        "{}",
        serde_json::to_string(result.result()).unwrap()
    );
    assert_eq!(result.result().done, 4);
    assert_eq!(result.writes(), [24953, 29333, 29622, 25231]);
    assert!(original
        .rows()
        .iter()
        .all(|row| !row.progress.pending() && row.progress.native_close.is_some()));
    assert!(original.budget_rows().is_empty());
    assert!(!original.sentinel().exists());
}

#[tokio::test]
async fn clock15_before_wire_expired_cancelled_or_changed_original_is_not_renewed() {
    for fault in 0..3 {
        let mut row = options();
        row["meme_only"] = json!(false);
        let original = OriginalFixture::new(row);
        let source = original.source.path().join("task_params.json");
        arm(
            Checkpoint::BeforeWire,
            Box::new(move |actor, cancel| match fault {
                0 => {
                    let age = actor
                        .native_clock
                        .as_ref()
                        .unwrap()
                        .sampled_at_for_test()
                        .elapsed();
                    std::thread::sleep(Duration::from_millis(10050).saturating_sub(age));
                }
                1 => cancel.cancel(),
                _ => {
                    let mut bytes = fs::read(&source).unwrap();
                    bytes.push(b' ');
                    fs::write(&source, bytes).unwrap();
                }
            }),
        );
        let result = run(&original, Entry::Canonical, Plan::new(Profile::FourEarned)).await;
        assert_eq!(result.result().kind, Kind::Failed);
        assert_eq!(result.result().done, 0);
        assert!(result.writes().is_empty());
        assert!(!result.trace.commands.contains(&1199));
        assert!(
            original
                .rows()
                .iter()
                .all(|row| row.progress.pending() == (fault == 2)),
            "fault={fault}"
        );
        assert!(original.budget_rows().is_empty());
    }
}

#[tokio::test]
async fn clock15_refresh_cannot_replace_original_role_day_or_advancing_native_clock() {
    for fault in [
        Fault::Clock15RoleAtRefresh,
        Fault::Clock15DayAtRefresh,
        Fault::Clock15FrozenAtRefresh,
    ] {
        let mut row = options();
        row["meme_only"] = json!(false);
        let original = OriginalFixture::new(row);
        arm(
            Checkpoint::BeforeWire,
            Box::new(|actor, _| {
                let age = actor
                    .native_clock
                    .as_ref()
                    .unwrap()
                    .sampled_at_for_test()
                    .elapsed();
                std::thread::sleep(Duration::from_millis(9200).saturating_sub(age));
            }),
        );
        let mut plan = Plan::new(Profile::FourEarned);
        plan.fault = fault;
        let result = run(&original, Entry::Canonical, plan).await;
        assert_eq!(result.result().kind, Kind::Failed);
        assert_eq!(result.result().done, 0);
        assert!(result.writes().is_empty());
        assert_eq!(
            result
                .trace
                .commands
                .iter()
                .filter(|command| **command == 1199)
                .count(),
            1
        );
        assert!(original.rows().iter().all(|row| !row.progress.pending()));
        assert!(original.budget_rows().is_empty());
    }
}

#[test]
fn completed_family_can_refresh_before_next_family_after_actual_scheduler_delay() {
    arm(
        Checkpoint::AfterClose,
        Box::new(|_, _| {
            std::thread::sleep(Duration::from_millis(10_050));
        }),
    );
    session_four_original_earned_families_close_without_budget_debits();
}

#[tokio::test]
async fn session_combined_owned_tracks_use_one_native_tier_and_one_count() {
    let original = OriginalFixture::new(options());
    let result = run(&original, Entry::Canonical, Plan::new(Profile::MemeBoth)).await;
    assert_eq!(
        result.result().kind,
        Kind::Completed,
        "{}",
        result.result().detail
    );
    assert_eq!(result.result().done, 1);
    assert_eq!(result.writes(), [29622]);
    let rows = original.rows();
    assert_eq!(rows[0].target.recipe.tracks.len(), 1);
    assert!(rows[0].target.recipe.tracks[0].junior && rows[0].target.recipe.tracks[0].senior);
    assert_eq!(rows[0].claims, 1);
    assert!(original.budget_rows().is_empty());
}

#[tokio::test]
async fn session_profitable_junior_activation_saves_exact_debit_and_attributed_return() {
    let mut row = options();
    row["meme_only"] = json!(false);
    row["unlock_profitable"] = json!(true);
    let original = OriginalFixture::new(row);
    let result = run(&original, Entry::Canonical, Plan::new(Profile::HolidayPaid)).await;
    assert_eq!(
        result.result().kind,
        Kind::Completed,
        "{}",
        result.result().detail
    );
    assert_eq!(result.result().done, 1);
    assert_eq!(result.writes(), [29332, 29333]);
    assert_eq!(
        original.budget_rows(),
        [(100, Some(100), 200, "confirmed".into())]
    );
    let rows = original.rows();
    assert!(rows[0].progress.debit().is_some());
    assert_eq!(rows[0].progress.income(&rows[0].target), 200);
    assert!(!rows[0].progress.pending());
}

#[tokio::test]
async fn session_red_only_funding_and_explicit_meme_resource_policy_are_preserved() {
    let mut row = options();
    row["unlock_profitable"] = json!(true);
    row["allow_meme_resources"] = json!(true);
    let original = OriginalFixture::new(row);
    let mut plan = Plan::new(Profile::MemePaid);
    plan.gold = 0;
    plan.red = 200;
    let result = run(&original, Entry::Canonical, plan).await;
    assert_eq!(
        result.result().kind,
        Kind::Completed,
        "{}",
        result.result().detail
    );
    assert_eq!(result.writes(), [29621, 29622]);
    assert_eq!(
        original.budget_rows(),
        [(150, Some(150), 0, "confirmed".into())]
    );
    assert_eq!(
        original.rows()[0].target.recipe.policy,
        "user-authorized-meme-resources"
    );
}

#[tokio::test]
async fn session_purchase_off_and_zero_unlock_cost_keep_earned_claims() {
    for cost in [0, 200] {
        let mut row = options();
        row["max_unlock_cost"] = json!(cost);
        let original = OriginalFixture::new(row);
        let result = run(&original, Entry::Canonical, Plan::new(Profile::MemeOwned)).await;
        assert_eq!(
            result.result().kind,
            Kind::Completed,
            "{}",
            result.result().detail
        );
        assert_eq!(result.result().done, 1);
        assert_eq!(result.writes(), [29622]);
        assert!(original.budget_rows().is_empty());
    }
}

#[tokio::test]
async fn session_unprofitable_junior_and_unapproved_meme_items_never_activate() {
    for profile in [Profile::UnprofitableHoliday, Profile::MemePaid] {
        let mut row = options();
        row["meme_only"] = json!(false);
        row["unlock_profitable"] = json!(true);
        let original = OriginalFixture::new(row);
        let result = run(&original, Entry::Canonical, Plan::new(profile)).await;
        assert_eq!(
            result.result().kind,
            Kind::Ready,
            "{}",
            result.result().detail
        );
        assert_eq!(result.result().done, 0);
        assert!(result.writes().is_empty());
        assert!(original.rows().is_empty());
        assert!(original.budget_rows().is_empty());
    }
}

#[tokio::test]
async fn session_shared_max_claim_stops_after_first_family_without_buying() {
    let mut row = options();
    row["meme_only"] = json!(false);
    row["max_claim"] = json!(1);
    let original = OriginalFixture::new(row);
    let result = run(&original, Entry::Canonical, Plan::new(Profile::FourEarned)).await;
    assert_eq!(
        result.result().kind,
        Kind::Completed,
        "{}",
        result.result().detail
    );
    assert_eq!(result.result().done, 1);
    assert_eq!(result.writes(), [24953]);
    assert_eq!(original.rows().len(), 1);
}

#[tokio::test]
async fn session_empty_run_has_no_receipt_or_mutation() {
    let original = OriginalFixture::new(options());
    let result = run(&original, Entry::Canonical, Plan::new(Profile::Empty)).await;
    assert_eq!(
        result.result().kind,
        Kind::Ready,
        "{}",
        result.result().detail
    );
    assert_eq!(result.result().done, 0);
    assert!(result.writes().is_empty());
    assert!(original.rows().is_empty());
    assert!(original.budget_rows().is_empty());
}

#[tokio::test]
async fn session_preview_claim_off_and_zero_limit_never_create_native_authority() {
    for (key, value) in [
        ("dry_run", json!(true)),
        ("claim", json!(false)),
        ("max_claim", json!(0)),
    ] {
        let mut row = options();
        row[key] = value;
        let original = OriginalFixture::new(row);
        let lock_before = fs::read(original.source.path().join("unattended.lock")).unwrap();
        let result = run(&original, Entry::Canonical, Plan::new(Profile::MemeOwned)).await;
        assert_eq!(
            result.result().kind,
            Kind::Queried,
            "{}",
            result.result().detail
        );
        assert_eq!(result.result().done, 0);
        assert!(result.result().remaining_rewards > 0);
        assert!(result.writes().is_empty());
        assert!(original.rows().is_empty());
        assert!(!original.sentinel().exists());
        assert_eq!(
            fs::read(original.source.path().join("unattended.lock")).unwrap(),
            lock_before
        );
    }
}

#[tokio::test]
async fn session_preview_retains_original_pending_and_existing_sentinel_bytes() {
    let mut row = options();
    row["dry_run"] = json!(true);
    let original = OriginalFixture::new(row);
    fs::create_dir(original.sentinel().parent().unwrap()).unwrap();
    let raw = serde_json::to_vec(&json!({
        "version":1,"role":[7,"ns_300"],"pending":{
            "query":29620,"group":0,"end_time":1000,"day":0,"stage":"claim","reward_id":1,
        },"completed":{},
    }))
    .unwrap();
    fs::write(original.old_receipt(), &raw).unwrap();
    fs::write(original.sentinel(), b"old-unresolved-native-owner").unwrap();
    let result = run(&original, Entry::Canonical, Plan::new(Profile::MemeOwned)).await;
    assert_eq!(
        result.result().kind,
        Kind::Queried,
        "{}",
        result.result().detail
    );
    assert!(result.writes().is_empty());
    assert_eq!(fs::read(original.old_receipt()).unwrap(), raw);
    assert_eq!(
        fs::read(original.sentinel()).unwrap(),
        b"old-unresolved-native-owner"
    );
    assert!(!original
        .source
        .path()
        .join("diamond_spending.sqlite3")
        .exists());
}

#[tokio::test]
async fn native_holiday_entry_reads_only_29331_and_never_activates() {
    let mut row = options();
    row["meme_only"] = json!(false);
    row["unlock_profitable"] = json!(true);
    let original = OriginalFixture::new(row);
    let result = run(
        &original,
        Entry::NativeHoliday,
        Plan::new(Profile::FourEarned),
    )
    .await;
    assert_eq!(
        result.result().kind,
        Kind::Completed,
        "{}",
        result.result().detail
    );
    assert_eq!(result.result().done, 1);
    assert_eq!(result.writes(), [29333]);
    assert!(!result
        .trace
        .commands
        .iter()
        .any(|command| [24952, 29620, 25219].contains(command)));
}

#[tokio::test]
async fn negative_ack_is_durable_but_never_counted_or_replayed() {
    let original = OriginalFixture::new(options());
    let mut plan = Plan::new(Profile::MemeOwned);
    plan.fault = Fault::NegativeAck;
    let result = run(&original, Entry::Canonical, plan).await;
    assert_unknown(&original, &result, 0);
    assert_eq!(result.writes(), [29622]);
    let rows = original.rows();
    assert_eq!(
        rows[0].progress.steps[0].ack.as_ref().unwrap().data["flag"],
        0
    );
    assert!(rows[0].progress.steps[0].after.is_none());
    let bytes = rows[0].progress_raw.clone();
    let retry = run(&original, Entry::Canonical, Plan::new(Profile::MemeOwned)).await;
    assert!(retry.summary.is_err());
    assert!(retry.trace.commands.is_empty());
    assert_eq!(original.rows()[0].progress_raw, bytes);
}

#[tokio::test]
async fn missing_duplicate_and_partial_reply_keep_attempted_receipts_without_replay() {
    for fault in [
        Fault::MissingAck,
        Fault::DuplicateAck,
        Fault::PartialReply,
        Fault::Disconnect,
    ] {
        let original = OriginalFixture::new(options());
        let mut plan = Plan::new(Profile::MemeOwned);
        plan.fault = fault;
        let result = run(&original, Entry::Canonical, plan).await;
        assert_unknown(&original, &result, 0);
        assert_eq!(result.writes(), [29622]);
        let rows = original.rows();
        assert!(rows[0].progress.steps[0].wire.is_some());
        assert!(rows[0].progress.steps[0].after.is_none());
        let retry = run(&original, Entry::Canonical, Plan::new(Profile::MemeOwned)).await;
        assert!(retry.summary.is_err());
        assert!(retry.trace.commands.is_empty());
    }
}

#[tokio::test]
async fn cancellation_after_handoff_keeps_original_wire_fence_without_sending() {
    let original = OriginalFixture::new(options());
    arm(
        Checkpoint::AfterHandoff,
        Box::new(|_, cancel| cancel.cancel()),
    );
    let result = run(&original, Entry::Canonical, Plan::new(Profile::MemeOwned)).await;
    assert_unknown(&original, &result, 0);
    assert!(result.writes().is_empty());
    assert!(original.rows()[0].progress.steps[0].wire.is_some());
}

#[tokio::test]
async fn cancellation_after_ack_receive_before_proof_saves_known_ack_without_replay() {
    let original = OriginalFixture::new(options());
    arm(
        Checkpoint::AfterAckReceive,
        Box::new(|_, cancel| cancel.cancel()),
    );
    let result = run(&original, Entry::Canonical, Plan::new(Profile::MemeOwned)).await;
    assert_unknown(&original, &result, 0);
    assert_eq!(result.writes(), [29622]);
    assert_eq!(result.trace.commands.last(), Some(&29622));
    let rows = original.rows();
    assert!(rows[0].progress.steps[0].ack.is_some());
    assert!(rows[0].progress.steps[0].after.is_none());
    let progress = rows[0].progress_raw.clone();
    let retry = run(&original, Entry::Canonical, Plan::new(Profile::MemeOwned)).await;
    assert!(retry.summary.is_err());
    assert!(retry.trace.commands.is_empty());
    assert_eq!(original.rows()[0].progress_raw, progress);
}

#[tokio::test]
async fn actor_stop_after_ack_receive_before_proof_saves_known_ack_without_replay() {
    let original = OriginalFixture::new(options());
    arm(
        Checkpoint::AfterAckReceive,
        Box::new(|actor, _| actor.stop.cancel()),
    );
    let result = run(&original, Entry::Canonical, Plan::new(Profile::MemeOwned)).await;
    assert_unknown(&original, &result, 0);
    assert_eq!(result.writes(), [29622]);
    assert_eq!(result.trace.commands.last(), Some(&29622));
    let rows = original.rows();
    assert!(rows[0].progress.steps[0].ack.is_some());
    assert!(rows[0].progress.steps[0].after.is_none());
    let progress = rows[0].progress_raw.clone();
    let retry = run(&original, Entry::Canonical, Plan::new(Profile::MemeOwned)).await;
    assert!(retry.summary.is_err());
    assert!(retry.trace.commands.is_empty());
    assert_eq!(original.rows()[0].progress_raw, progress);
}

#[tokio::test]
async fn cancellation_after_state_receive_before_proof_saves_known_state_without_replay() {
    let original = OriginalFixture::new(options());
    arm(
        Checkpoint::AfterAck,
        Box::new(|actor, cancel| {
            actor.pass_receipt_test_shutdown_after_state(cancel.clone(), false);
        }),
    );
    let result = run(&original, Entry::Canonical, Plan::new(Profile::MemeOwned)).await;
    assert_unknown(&original, &result, 1);
    assert_eq!(result.writes(), [29622]);
    assert_eq!(result.trace.commands.last(), Some(&29620));
    let rows = original.rows();
    assert!(rows[0].progress.steps[0].ack.is_some());
    assert!(rows[0].progress.steps[0].after.is_some());
    let progress = rows[0].progress_raw.clone();
    let retry = run(&original, Entry::Canonical, Plan::new(Profile::MemeOwned)).await;
    assert!(retry.summary.is_err());
    assert!(retry.trace.commands.is_empty());
    assert_eq!(original.rows()[0].progress_raw, progress);
}

#[tokio::test]
async fn actor_stop_after_state_receive_before_proof_saves_known_state_without_replay() {
    let original = OriginalFixture::new(options());
    arm(
        Checkpoint::AfterAck,
        Box::new(|actor, cancel| {
            actor.pass_receipt_test_shutdown_after_state(cancel.clone(), true);
        }),
    );
    let result = run(&original, Entry::Canonical, Plan::new(Profile::MemeOwned)).await;
    assert_unknown(&original, &result, 1);
    assert_eq!(result.writes(), [29622]);
    assert_eq!(result.trace.commands.last(), Some(&29620));
    let rows = original.rows();
    assert!(rows[0].progress.steps[0].ack.is_some());
    assert!(rows[0].progress.steps[0].after.is_some());
    let progress = rows[0].progress_raw.clone();
    let retry = run(&original, Entry::Canonical, Plan::new(Profile::MemeOwned)).await;
    assert!(retry.summary.is_err());
    assert!(retry.trace.commands.is_empty());
    assert_eq!(original.rows()[0].progress_raw, progress);
}

#[tokio::test]
async fn cancellation_without_received_ack_keeps_attempted_unknown_and_never_replays() {
    let original = OriginalFixture::new(options());
    let mut plan = Plan::new(Profile::MemeOwned);
    plan.fault = Fault::MissingAckCancelled;
    let result = run(&original, Entry::Canonical, plan).await;
    assert_unknown(&original, &result, 0);
    assert_eq!(result.writes(), [29622]);
    assert_eq!(result.trace.commands.last(), Some(&29622));
    let rows = original.rows();
    assert!(rows[0].progress.steps[0].wire.is_some());
    assert!(rows[0].progress.steps[0].ack.is_none());
    assert!(rows[0].progress.steps[0].after.is_none());
    let progress = rows[0].progress_raw.clone();
    let retry = run(&original, Entry::Canonical, Plan::new(Profile::MemeOwned)).await;
    assert!(retry.summary.is_err());
    assert!(retry.trace.commands.is_empty());
    assert_eq!(original.rows()[0].progress_raw, progress);
}

#[tokio::test]
async fn cancellation_after_ack_saves_known_ack_before_stopping() {
    let original = OriginalFixture::new(options());
    arm(Checkpoint::AfterAck, Box::new(|_, cancel| cancel.cancel()));
    let result = run(&original, Entry::Canonical, Plan::new(Profile::MemeOwned)).await;
    assert_unknown(&original, &result, 0);
    assert_eq!(result.writes(), [29622]);
    let rows = original.rows();
    assert!(rows[0].progress.steps[0].ack.is_some());
    assert!(rows[0].progress.steps[0].after.is_none());
}

#[tokio::test]
async fn cancellation_after_state_keeps_one_confirmed_claim_and_prior_ack() {
    let original = OriginalFixture::new(options());
    arm(
        Checkpoint::AfterState,
        Box::new(|_, cancel| cancel.cancel()),
    );
    let result = run(&original, Entry::Canonical, Plan::new(Profile::MemeOwned)).await;
    assert_unknown(&original, &result, 1);
    let rows = original.rows();
    assert!(rows[0].progress.steps[0].ack.is_some());
    assert!(rows[0].progress.steps[0].after.is_some());
    assert!(rows[0].progress.terminal.is_none());
}

#[tokio::test]
async fn state_confirmed_before_later_asset_failure_retains_one_claim() {
    let original = OriginalFixture::new(options());
    let mut plan = Plan::new(Profile::MemeOwned);
    plan.fault = Fault::AssetsAfterClaim;
    let result = run(&original, Entry::Canonical, plan).await;
    assert_unknown(&original, &result, 1);
    assert_eq!(result.writes(), [29622]);
    let rows = original.rows();
    assert!(rows[0].progress.steps[0].ack.is_some());
    assert!(rows[0].progress.steps[0].after.is_some());
    assert!(rows[0].progress.terminal.is_none());
}

#[tokio::test]
async fn missing_final_items_preserve_state_count_but_refuse_delivery() {
    let original = OriginalFixture::new(options());
    let mut plan = Plan::new(Profile::MemeOwned);
    plan.fault = Fault::MissingDelivery;
    let result = run(&original, Entry::Canonical, plan).await;
    assert_unknown(&original, &result, 1);
    assert!(original.rows()[0].progress.terminal.is_none());
}

#[tokio::test]
async fn later_claim_disconnect_keeps_prior_confirmed_count_in_same_recipe() {
    let original = OriginalFixture::new(options());
    let mut plan = Plan::new(Profile::MemeTwo);
    plan.fault = Fault::SecondClaimDisconnect;
    let result = run(&original, Entry::Canonical, plan).await;
    assert_unknown(&original, &result, 1);
    assert_eq!(result.writes(), [29622, 29622]);
    let rows = original.rows();
    assert_eq!(rows[0].progress.steps.len(), 2);
    assert!(rows[0].progress.steps[0].after.is_some());
    assert!(rows[0].progress.steps[1].after.is_none());
}

#[tokio::test]
async fn close_commit_failure_keeps_delivered_terminal_count_and_sentinel() {
    let original = OriginalFixture::new(options());
    let database = original.source.path().join("diamond_spending.sqlite3");
    arm(
        Checkpoint::BeforeClose,
        Box::new(move |_, _| {
            let db = rusqlite::Connection::open(&database).unwrap();
            db.execute_batch(
                "CREATE TRIGGER executor01_fail_close BEFORE UPDATE ON battlepass_runs
             WHEN NEW.progress_json LIKE '%\"native_close\":{%'
             BEGIN SELECT RAISE(ABORT,'executor07 native close fixture'); END;",
            )
            .unwrap();
        }),
    );
    let result = run(&original, Entry::Canonical, Plan::new(Profile::MemeOwned)).await;
    // Delivery already committed. The failing close transaction retains its
    // awaiting-close fence even when that same SQL fault prevents appending an
    // additional unknown diagnostic; confirmed delivery is not undone.
    assert_eq!(result.result().kind,Kind::Failed,"{}",result.result().detail);
    assert_eq!(result.result().done,1);
    assert_eq!(result.writes(),[29622]);
    let rows = original.rows();
    assert_eq!(rows.len(),1);assert_eq!(rows[0].claims,1);
    assert!(rows[0].progress.pending());
    let sentinel=fs::read(original.sentinel()).unwrap();
    assert_eq!(sentinel,result.sentinel.as_ref().unwrap().as_slice());
    assert_eq!(rows[0].state, "confirmed");
    assert!(matches!(
        rows[0].progress.terminal,
        Some(Terminal::ManagedDelivery { .. })
    ));
    assert!(rows[0].progress.awaiting_native_close);
    assert!(rows[0].progress.native_close.is_none());
    let original_progress=rows[0].progress_raw.clone();
    // Remove only the injected SQL fault. The original pending receipt must
    // keep blocking a new claim even after its schema is usable again.
    rusqlite::Connection::open(original.source.path().join("diamond_spending.sqlite3")).unwrap()
        .execute_batch("DROP TRIGGER executor01_fail_close").unwrap();
    original.assert_pending();
    // The original durable fence blocks a fresh session from replaying the
    // already delivered claim while native-close persistence remains failed.
    let retry=run(&original,Entry::Canonical,Plan::new(Profile::MemeOwned)).await;
    assert!(retry.writes().is_empty());assert!(retry.trace.commands.is_empty());
    let refusal=retry.summary.as_ref().err().expect("fresh native factory must reject the original sentinel before any query");
    assert!(refusal.contains("running or crash-left battle-pass sentinel"),"{refusal}");
    let after=original.rows();assert_eq!(after.len(),1);assert_eq!(after[0].progress_raw,original_progress);
    assert_eq!(fs::read(original.sentinel()).unwrap(),sentinel);
}

#[tokio::test]
async fn role_day_and_saved_revision_changes_stop_before_first_mutation() {
    for fault in [
        Fault::RoleBeforeAction,
        Fault::DayBeforeAction,
        Fault::RevisionBeforeAction,
    ] {
        let original = OriginalFixture::new(options());
        let mut plan = Plan::new(Profile::MemeOwned);
        plan.fault = fault;
        let result = run(&original, Entry::Canonical, plan).await;
        assert_eq!(
            result.result().kind,
            Kind::Failed,
            "{}",
            result.result().detail
        );
        assert_eq!(result.result().done, 0);
        assert!(result.writes().is_empty());
        assert!(original.rows().is_empty());
    }
}

#[tokio::test]
async fn original_config_change_after_commit_blocks_wire_and_retains_fence() {
    let original = OriginalFixture::new(options());
    let source = original.source.path().join("task_params.json");
    arm(
        Checkpoint::AfterHandoff,
        Box::new(move |_, _| {
            fs::write(&source, b"{\"battlepass\":{\"claim\":false}}").unwrap();
        }),
    );
    let result = run(&original, Entry::Canonical, Plan::new(Profile::MemeOwned)).await;
    assert_eq!(result.result().kind, Kind::Failed);
    assert!(result.writes().is_empty());
    let rows = original.rows();
    assert!(rows[0].progress.steps[0].wire.is_some());
    assert!(rows[0].progress.pending());
    assert_eq!(
        fs::read(original.sentinel()).unwrap(),
        result.sentinel.unwrap()
    );
}

#[tokio::test]
async fn deadline_crossed_after_commit_blocks_new_action_without_replay() {
    let original = OriginalFixture::new(options());
    arm(
        Checkpoint::AfterHandoff,
        Box::new(|actor, _| {
            actor.buffer.extend(frame(1199, json!({"time":NOW + 600})));
        }),
    );
    let result = run(&original, Entry::Canonical, Plan::new(Profile::MemeOwned)).await;
    assert_unknown(&original, &result, 0);
    assert!(result.writes().is_empty());
}

#[tokio::test]
async fn session_cancelled_before_queue_does_not_create_a_receipt_or_query() {
    let original = OriginalFixture::new(options());
    let (session, actor, _peer, scope) = seeded().await;
    let clock = actor
        .native_clock
        .as_ref()
        .unwrap()
        .observation(actor.session_nonce)
        .unwrap();
    let admission = original
        .admission
        .battlepass_run_origin(
            ACCOUNT,
            CHANNEL,
            &role(),
            &session,
            &scope,
            &clock,
            Entry::Canonical,
        )
        .unwrap();
    let cancel = CancellationToken::new();
    cancel.cancel();
    assert!(session.run_battlepass(admission, &cancel).await.is_err());
    assert!(original.rows().is_empty());
    drop(actor);
    drop(session);
    assert!(!original.sentinel().exists());
}

#[tokio::test]
async fn message_disconnect_custody_replies_and_drops_only_unused_admission() {
    let original = OriginalFixture::new(options());
    let (session, actor, _peer, scope) = seeded().await;
    let clock = actor
        .native_clock
        .as_ref()
        .unwrap()
        .observation(actor.session_nonce)
        .unwrap();
    let admission = original
        .admission
        .battlepass_run_origin(
            ACCOUNT,
            CHANNEL,
            &role(),
            &session,
            &scope,
            &clock,
            Entry::Canonical,
        )
        .unwrap();
    let (reply, receive) = oneshot::channel();
    PassMessage {
        daily_reply:None,
        composite_reply:None,
        admission,
        cancel: CancellationToken::new(),
        reply,
    }
    .disconnected();
    assert_eq!(
        receive.await.unwrap().unwrap_err(),
        Error::before(Cause::Disconnected)
    );
    assert!(original.rows().is_empty());
    drop(actor);
    drop(session);
    assert!(!original.sentinel().exists());
}

#[tokio::test]
async fn whole_actor_message_keeps_generic_queued_reads_after_the_family_close() {
    let original = OriginalFixture::new(options());
    let (session, actor, socket, scope) = seeded().await;
    let clock = actor
        .native_clock
        .as_ref()
        .unwrap()
        .observation(actor.session_nonce)
        .unwrap();
    let admission = original
        .admission
        .battlepass_run_origin(
            ACCOUNT,
            CHANNEL,
            &role(),
            &session,
            &scope,
            &clock,
            Entry::Canonical,
        )
        .unwrap();
    let server = peer(
        socket,
        Plan::new(Profile::MemeTwo),
        original.options.clone(),
        actor.index as usize,
        original.store.clone(),
        original.revision.clone(),
    );
    let first = server.first_claim.clone();
    let actor = tokio::spawn(actor.run());
    let cancel = CancellationToken::new();
    let run = session.run_battlepass(admission, &cancel);
    let queued = async {
        tokio::time::timeout(WAIT, first.notified()).await.unwrap();
        // This read has a distinctive supported time command; its actual send must
        // wait until the entire executor message releases the Actor.
        let codec = Codec::bundled().unwrap();
        session
            .request(
                codec,
                RequestSpec {
                    command: 1199,
                    expected: 1199,
                    effect: Effect::ReadOnly,
                    timeout: WAIT,
                },
                &json!({}),
                &CancellationToken::new(),
            )
            .await
            .unwrap()
    };
    let (summary, packet) = tokio::join!(run, queued);
    assert_eq!(summary.unwrap().done, 2);
    assert_eq!(packet.command, 1199);
    session.close().await;
    tokio::time::timeout(WAIT, actor).await.unwrap().unwrap();
    let trace = server.finish().await;
    assert_eq!(trace.commands.last(), Some(&1199));
    assert_eq!(
        trace
            .commands
            .iter()
            .filter(|&&command| command == 29622)
            .count(),
        2
    );
    assert!(!original.journal().pass_pending().unwrap());
}

// This is the same existing actual native TCP peer, not a Step/permission factory.
pub(in crate::transport) struct DailyV8Peer(Peer);
impl DailyV8Peer{pub(in crate::transport) async fn finish(self)->Vec<u16>{self.0.finish().await.commands}}
pub(in crate::transport) fn daily_v8_peer(socket:TcpStream,profile:u8,missing_ack:bool,options:PassOptions,signature_offset:usize,store:Store,revision:Option<String>)->DailyV8Peer{
    let mut plan=Plan::new(match profile{1=>Profile::MemeTwo,2=>Profile::FourEarned,3=>Profile::MemePaid,_=>Profile::MemeOwned});if missing_ack{plan.fault=Fault::MissingAck;}
    DailyV8Peer(peer(socket,plan,options,signature_offset,store,revision))
}

pub(in crate::transport) fn review_v8_after_handoff(hook:Box<dyn FnOnce(&CancellationToken)>){
 arm(Checkpoint::AfterHandoff,Box::new(move|_,cancel|hook(cancel)));
}

#[path="shared_heaven25231_native_tests.rs"]
mod shared_heaven25231_tests;

pub(in crate::transport) fn clear_composite_origin_handoff_test_hook(){clear_hook();}
