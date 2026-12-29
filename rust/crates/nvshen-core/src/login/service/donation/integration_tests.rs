#![cfg(windows)]

use super::{LoginService, Operation};
use crate::{
    codec::{self, Codec},
    donation::Rules,
    economic::{Guild, Journal as EconomicJournal, Quote, Revisions},
    economic_callers::{EconomicSelection, ExecutionAdmission},
    free_rewards::{Kind, ResultSummary},
    login::gateway::Role,
    settings::{Snapshot as SettingsSnapshot, Store},
    transport::{needs_signature, signing_fields, Effect, RequestSpec, Session, PREAMBLE},
};
use serde_json::{json, Value};
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    time::{timeout, Instant},
};
use tokio_util::sync::CancellationToken;

const NOW: i64 = 1793621877;
const WAIT: Duration = Duration::from_secs(4);
const MAX_BODY: usize = 4 * 1024 * 1024;

fn selected() -> Role {
    Role {
        rid: 7,
        server_id: "ns_300".into(),
        name: "Fixture".into(),
        level: 80,
    }
}

fn identity() -> String {
    crate::spending::identity("fixture-private-step", "gjx", 7, "ns_300").unwrap()
}

struct Settings {
    source: Option<tempfile::TempDir>,
    destination: tempfile::TempDir,
    legacy: PathBuf,
    store: Store,
    saved: SettingsSnapshot,
    admission: ExecutionAdmission,
    selected: EconomicSelection,
}

impl Settings {
    fn new(row: Value) -> Self {
        let source = tempfile::tempdir().unwrap();
        let destination = tempfile::tempdir().unwrap();
        std::fs::write(
            source.path().join("task_params.json"),
            serde_json::to_vec(&json!({"donate": row})).unwrap(),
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
        let selected = admission.select(&["donate".to_owned()]).unwrap();
        let legacy = source.path().canonicalize().unwrap();
        Self {
            source: Some(source),
            destination,
            legacy,
            store,
            saved,
            admission,
            selected,
        }
    }

    fn ledger(&self) -> PathBuf {
        self.legacy.join("diamond_spending.sqlite3")
    }

    fn no_alternate_ledger(&self) {
        assert!(!self
            .destination
            .path()
            .join("free-rewards-v1.sqlite3")
            .exists());
        assert!(!self
            .destination
            .path()
            .join("diamond_spending.sqlite3")
            .exists());
        assert!(!self
            .destination
            .path()
            .join("run-history-v1.sqlite3")
            .exists());
    }
}

struct Row {
    state: String,
    quote: Value,
    after: Option<Value>,
    resolutions: Vec<Value>,
}

fn rows(path: &Path) -> Vec<Row> {
    if !path.is_file() {
        return vec![];
    }
    let db =
        rusqlite::Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .unwrap();
    let mut statement = db.prepare(
        "SELECT state,quote_json,after_json,resolution_json FROM economic_actions ORDER BY rowid",
    ).unwrap();
    let mapped = statement
        .query_map([], |row| {
            let quote: String = row.get(1)?;
            let after: Option<String> = row.get(2)?;
            let resolutions: String = row.get(3)?;
            Ok(Row {
                state: row.get(0)?,
                quote: serde_json::from_str(&quote).unwrap(),
                after: after.map(|value| serde_json::from_str(&value).unwrap()),
                resolutions: serde_json::from_str(&resolutions).unwrap(),
            })
        })
        .unwrap();
    mapped.collect::<Result<Vec<_>, _>>().unwrap()
}

fn frame(command: u16, values: Value) -> Vec<u8> {
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    let body = codec::encode_fields(&codec.schema.recv[&command.to_string()], &values, 0).unwrap();
    codec::frame(command, &body).unwrap()
}

fn role(rid: u32, tail: bool) -> Vec<u8> {
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    let mut body = codec::encode_fields(
        &codec.schema.recv["10301"],
        &json!({
            "rid":rid,"srv_id":"ns_300","name":if rid == 7 {"Fixture"} else {"Other"},
            "lev":81,"gid":9,"gsrv_id":"ns_300",
        }),
        0,
    )
    .unwrap();
    if tail {
        body.push(1);
    }
    codec::frame(10301, &body).unwrap()
}

fn guild() -> Vec<u8> {
    frame(13518, json!({"gid":9,"gsrv_id":"ns_300"}))
}

fn full(coin: u32) -> Vec<u8> {
    frame(10302, json!({"coin":coin,"gold":500,"red_gold":30}))
}

fn delta(coin: u32) -> Vec<u8> {
    frame(10305, json!({"assets":[{"label":1,"val":coin}]}))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fault {
    None,
    WrongRole,
    RoleTail,
    MissingRole,
    RoleDuringRead,
    UnknownBox,
    CancelBefore,
    CancelAfterAck,
    CancelAfterPrefix,
    SettingsDuringRead,
    DayDuringRead,
    ReadEof,
    ClockEof,
}

struct Model {
    own: [u8; 3],
    claimed: BTreeSet<u8>,
    activity: u32,
    coin: u32,
    fault: Fault,
}

impl Model {
    fn new(fault: Fault) -> Self {
        Self {
            own: [0, 0, 0],
            claimed: BTreeSet::new(),
            activity: 3000,
            coin: 50000,
            fault,
        }
    }

    fn own_frame(&self) -> Vec<u8> {
        frame(
            13523,
            json!({
                "donate_list":self.own.iter().enumerate().map(|(index, count)| {
                    json!({"type":index + 1,"num":count})
                }).collect::<Vec<_>>(),
                "boxes":self.claimed.iter().map(|id| json!({"box_id":id})).collect::<Vec<_>>(),
                "donate_exp":self.activity,"day_send_num":0,"day_recv_num":0,
            }),
        )
    }
}

#[derive(Debug)]
struct PeerReport {
    commands: Vec<(u16, Value)>,
    mutations: Vec<(u16, Value)>,
    guild_reads: usize,
    barrier: Option<&'static str>,
    changed_revision: Option<String>,
    coin: u32,
}

async fn wire(peer: &mut TcpStream) -> Option<(u16, Vec<u8>)> {
    timeout(WAIT, async {
        let mut first = [0u8; 1];
        if peer.read(&mut first).await.unwrap() == 0 {
            return None;
        }
        let mut size = [0u8; 4];
        size[0] = first[0];
        peer.read_exact(&mut size[1..]).await.unwrap();
        let size = u32::from_be_bytes(size) as usize;
        assert!((2..=MAX_BODY + 2).contains(&size));
        let command = peer.read_u16().await.unwrap();
        let mut body = vec![0; size - 2];
        peer.read_exact(&mut body).await.unwrap();
        Some((command, body))
    })
    .await
    .expect("bounded native peer frame read")
}

async fn request(peer: &mut TcpStream, index: &mut u32) -> Option<(u16, Value)> {
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    let (mut command, mut body) = wire(peer).await?;
    let signature = if command == 1197 {
        let mut used = 0;
        let signature =
            codec::decode_fields(&codec.schema.send["1197"], &body, &mut used, 0).unwrap();
        assert_eq!(used, body.len());
        *index += 1;
        let (actual, values) = wire(peer).await.expect("signed native request follows1197");
        command = actual;
        body = values;
        Some(signature)
    } else {
        None
    };
    if needs_signature(command) {
        let signature = signature.expect("registered signed command requires1197");
        assert_eq!(signature["idx"], *index);
        assert_eq!(
            signature,
            signing_fields(command, *index, signature["time"].as_u64().unwrap() as u32,)
        );
    } else {
        assert!(
            signature.is_none(),
            "unsigned full-coin refresh has no signature prefix"
        );
    }
    let mut used = 0;
    let values = codec::decode_fields(
        &codec.schema.send[&command.to_string()],
        &body,
        &mut used,
        0,
    )
    .unwrap();
    assert_eq!(used, body.len());
    Some((command, values))
}

async fn send(peer: &mut TcpStream, bytes: &[u8]) {
    timeout(WAIT, peer.write_all(bytes)).await.unwrap().unwrap();
}

async fn terminal(peer: &mut TcpStream) {
    peer.shutdown().await.unwrap();
    let mut byte = [0u8; 1];
    assert_eq!(
        timeout(WAIT, peer.read(&mut byte)).await.unwrap().unwrap(),
        0,
        "no continuation, mutation or retry after terminal native boundary",
    );
}

async fn serve(
    mut peer: TcpStream,
    mut model: Model,
    cancel: CancellationToken,
    settings: Option<(Store, Option<String>)>,
) -> PeerReport {
    peer.set_nodelay(true).unwrap();
    let mut preamble = vec![0; PREAMBLE.len()];
    timeout(WAIT, peer.read_exact(&mut preamble))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(preamble, PREAMBLE);
    let mut initial = if model.fault == Fault::MissingRole {
        vec![]
    } else {
        role(
            if model.fault == Fault::WrongRole {
                8
            } else {
                7
            },
            model.fault == Fault::RoleTail,
        )
    };
    initial.extend(full(model.coin));
    send(&mut peer, &initial).await;
    let mut report = PeerReport {
        commands: vec![],
        mutations: vec![],
        guild_reads: 0,
        barrier: None,
        changed_revision: None,
        coin: model.coin,
    };
    let mut index = 0;
    let started = Instant::now();
    while let Some((command, values)) = request(&mut peer, &mut index).await {
        assert!(
            report.commands.len() < 128,
            "finite private-step native request budget"
        );
        report.commands.push((command, values.clone()));
        assert_eq!(
            values,
            if command == 13524 {
                json!({"type":1})
            } else if command == 13574 {
                json!({"box_id":values["box_id"]})
            } else {
                json!({})
            }
        );
        let mut response = vec![];
        match command {
            1199 => {
                if model.fault == Fault::ClockEof {
                    assert_eq!(report.commands.len(), 2);
                    report.barrier = Some("clock-request");
                    terminal(&mut peer).await;
                    break;
                }
                response.extend(frame(
                    1199,
                    json!({
                        "time":NOW + i64::try_from(started.elapsed().as_secs()).unwrap(),
                    }),
                ));
            }
            13518 => {
                if model.fault == Fault::ClockEof && report.commands.len() == 1 {
                    response.extend(guild());
                } else {
                    report.guild_reads += 1;
                    let after_ack = model.fault == Fault::CancelAfterAck && report.guild_reads == 3;
                    let after_prefix =
                        model.fault == Fault::CancelAfterPrefix && report.guild_reads == 4;
                    if after_ack || after_prefix {
                        assert_eq!(report.mutations, vec![(13524, json!({"type":1}))]);
                        report.barrier = Some(if after_ack {
                            "post-ack-read"
                        } else {
                            "post-prefix-read"
                        });
                        cancel.cancel();
                        terminal(&mut peer).await;
                        break;
                    }
                    if model.fault == Fault::ReadEof && report.guild_reads == 1 {
                        report.barrier = Some("first-guild-read");
                        terminal(&mut peer).await;
                        break;
                    }
                    if model.fault == Fault::SettingsDuringRead && report.guild_reads == 1 {
                        report.barrier = Some("settings-before-first-guild-reply");
                        let (store, revision) = settings.as_ref().expect("original settings edit");
                        store.inject_external_change_for_test(revision.as_deref(),|document| {
                            document["params"]["donate"]["do_donate"]=json!(false);
                            document["params"]["donate"]["claim"]=json!(false);
                        }).unwrap();
                        let saved=store.snapshot().unwrap();
                        assert_ne!(saved.revision, *revision);
                        report.changed_revision = saved.revision;
                    }
                    if model.fault == Fault::DayDuringRead && report.guild_reads == 1 {
                        report.barrier = Some("day-before-first-guild-reply");
                        response.extend(frame(1199, json!({"time":NOW + 86400})));
                    }
                    if model.fault == Fault::RoleDuringRead && report.guild_reads == 1 {
                        report.barrier = Some("role-before-first-guild-reply");
                        response.extend(role(8, false));
                    }
                    response.extend(guild());
                }
            }
            13523 => response.extend(model.own_frame()),
            10300 => response.extend(full(model.coin)),
            13524 => {
                assert!(!report.mutations.iter().any(|row| row.0 == 13524));
                report.mutations.push((command, values));
                model.own[0] = 1;
                model.activity += 50;
                model.coin -= 20000;
                response.extend(frame(13524, json!({"code":1,"msg":""})));
                response.extend(delta(model.coin));
            }
            13574 => {
                let id = u8::try_from(values["box_id"].as_u64().unwrap()).unwrap();
                assert!((1..=3).contains(&id));
                assert!(!model.claimed.contains(&id), "no repeated box action");
                report.mutations.push((command, values));
                let unknown = model.fault == Fault::UnknownBox;
                response.extend(frame(
                    13574,
                    json!({
                        "code":if unknown {2} else {1},"msg":"","box_id":id,
                    }),
                ));
                if !unknown {
                    model.claimed.insert(id);
                    model.coin += match id {
                        1 => 10000,
                        2 => 15000,
                        _ => 20000,
                    };
                    response.extend(delta(model.coin));
                }
            }
            other => panic!("unregistered private-step request {other}"),
        }
        send(&mut peer, &response).await;
    }
    report.coin = model.coin;
    report
}

struct Executed {
    result: Result<ResultSummary, String>,
    peer: PeerReport,
    operation_cancelled: bool,
}

async fn execute(settings: &Settings, model: Model) -> Executed {
    let service =
        LoginService::with_lease_root(settings.destination.path().join("leases")).unwrap();
    let operation: Operation = service.begin().unwrap();
    let fault = model.fault;
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let codec = Arc::new(Codec::new(crate::PROTOCOL).unwrap());
    let connect_cancel = CancellationToken::new();
    let (session, peer) = tokio::join!(
        Session::connect(address, codec.clone(), &connect_cancel),
        timeout(WAIT, listener.accept()),
    );
    let session = session.unwrap();
    let (peer, _) = peer.unwrap().unwrap();
    let edit = (fault == Fault::SettingsDuringRead)
        .then(|| (settings.store.clone(), settings.saved.revision.clone()));
    let server = tokio::spawn(serve(peer, model, operation.cancel.clone(), edit));
    // This explicit read proves initial role/full frames were consumed before the step.
    let bootstrap_command = if fault == Fault::ClockEof {
        13518
    } else {
        1199
    };
    let bootstrap = session
        .request(
            &codec,
            RequestSpec {
                command: bootstrap_command,
                expected: bootstrap_command,
                effect: Effect::ReadOnly,
                timeout: WAIT,
            },
            &json!({}),
            &CancellationToken::new(),
        )
        .await;
    if fault == Fault::CancelBefore {
        operation.cancel.cancel();
    }
    let result = if bootstrap.is_ok() {
        service
            .run_donation_task(
                &operation,
                &session,
                &selected(),
                &settings.admission,
                &settings.selected,
                &identity(),
            )
            .await
    } else {
        Err("explicit loopback bootstrap failed before private step".into())
    };
    // Never drop a possibly sent step: await it above, then close and collect the peer.
    service.finish(&operation);
    session.close().await;
    let peer = server
        .await
        .expect("native peer task must finish without ignored panic");
    assert!(bootstrap.is_ok(), "native bootstrap failed: {bootstrap:?}");
    assert!(!session.is_connected());
    assert!(service.operation.lock().unwrap().is_none());
    settings.no_alternate_ledger();
    Executed {
        result,
        peer,
        operation_cancelled: operation.cancel.is_cancelled(),
    }
}

fn summary(run: &Executed, kind: Kind, done: usize) -> &ResultSummary {
    let value = run
        .result
        .as_ref()
        .expect("private step should preserve its engine summary");
    assert_eq!(value.task, "donate");
    assert_eq!(value.kind, kind, "{}", value.detail);
    assert_eq!(value.done, done, "{}", value.detail);
    value
}

fn unknown(settings: &Settings, confirmed: usize) {
    let rows = rows(&settings.ledger());
    assert_eq!(rows.len(), confirmed + 1);
    assert!(rows[..confirmed].iter().all(|row| row.state == "confirmed"));
    let tail = &rows[confirmed];
    assert_eq!(tail.state, "attempted");
    assert!(tail.after.is_none());
    assert_eq!(tail.resolutions.len(), 1);
    assert_eq!(tail.resolutions[0]["resolution"], "unknown");
    assert_eq!(tail.resolutions[0]["businessConfirmed"], false);
}

#[tokio::test]
async fn private_donation_step_dry_and_already_done_inspect_without_consumption() {
    for dry in [false, true] {
        let settings = Settings::new(json!({
            "do_donate":true,"claim":true,"dry_run":dry,"types":[1],
        }));
        let mut model = Model::new(Fault::None);
        if !dry {
            model.own[0] = 1;
            model.claimed.extend([1, 2, 3]);
        }
        let run = execute(&settings, model).await;
        summary(&run, if dry { Kind::Queried } else { Kind::Skipped }, 0);
        assert!(run.peer.commands.iter().any(|row| row.0 == 13518));
        assert!(run.peer.commands.iter().any(|row| row.0 == 13523));
        assert!(run.peer.commands.iter().any(|row| row.0 == 10300));
        assert!(run.peer.mutations.is_empty());
        assert!(!settings.ledger().exists());
        if dry {
            assert!(!settings.legacy.join("unattended.lock").exists());
        }
    }
}

#[tokio::test]
async fn private_donation_step_one_coin_or_three_boxes_preserves_original_options() {
    for donate in [false, true] {
        let settings = Settings::new(json!({"do_donate":donate,"claim":!donate,"types":[1]}));
        let _trace = crate::donation::engine::testing::install(|label| {
            eprintln!("[donation-options-checkpoint] {label}");
        });
        let run = execute(&settings, Model::new(Fault::None)).await;
        if !run.result.as_ref().is_ok_and(|value| {
            value.kind == Kind::Completed && value.done == if donate { 1 } else { 3 }
        }) {
            eprintln!(
                "[donation-options-failure] donate={donate} result={:#?} peer={:#?} cancelled={}",
                run.result, run.peer, run.operation_cancelled,
            );
            let saved = rows(&settings.ledger());
            let evidence = saved
                .iter()
                .map(|row| {
                    json!({
                        "state":row.state,"quote":row.quote,"after":row.after,
                        "resolutions":row.resolutions,
                    })
                })
                .collect::<Vec<_>>();
            eprintln!("[donation-options-ledger] {}", json!(evidence));
        }
        summary(&run, Kind::Completed, if donate { 1 } else { 3 });
        let expected = if donate {
            vec![(13524, json!({"type":1}))]
        } else {
            (1..=3).map(|id| (13574, json!({"box_id":id}))).collect()
        };
        assert_eq!(run.peer.mutations, expected);
        let rows = rows(&settings.ledger());
        assert_eq!(rows.len(), if donate { 1 } else { 3 });
        assert!(rows.iter().all(|row| row.state == "confirmed"));
    }
}

#[tokio::test]
async fn private_donation_step_coin_then_all_boxes_has_exact_native_and_durable_prefix() {
    let settings = Settings::new(json!({"donate":true,"claim":true,"types":[1]}));
    assert_eq!(
        settings.admission.reward_admission().params["donate"]["do_donate"],
        false
    );
    let run = execute(&settings, Model::new(Fault::None)).await;
    let result = summary(&run, Kind::Completed, 4);
    assert_eq!(result.remaining_rewards, 0);
    assert_eq!(
        run.peer.mutations,
        vec![
            (13524, json!({"type":1})),
            (13574, json!({"box_id":1})),
            (13574, json!({"box_id":2})),
            (13574, json!({"box_id":3})),
        ]
    );
    assert_eq!(run.peer.coin, 75000);
    let rows = rows(&settings.ledger());
    assert_eq!(rows.len(), 4);
    for row in rows {
        assert_eq!(row.state, "confirmed");
        assert_eq!(
            row.quote["revisions"]["settings"],
            settings.saved.revision.clone().unwrap()
        );
        let native = &row.after.as_ref().unwrap()["native"];
        let before = native["before_sequence"].as_u64().unwrap();
        let ack = native["ack"]["sequence"].as_u64().unwrap();
        let after = native["after_sequence"].as_u64().unwrap();
        assert!(0 < before && before < ack && ack < after);
        assert_eq!(
            native["evidence"]["publicationScope"]["sessionPinned"],
            true
        );
    }
}

#[tokio::test]
async fn private_donation_step_unknown_box_preserves_confirmed_donation_and_stops() {
    let settings = Settings::new(json!({"do_donate":true,"claim":true}));
    let run = execute(&settings, Model::new(Fault::UnknownBox)).await;
    let result = summary(&run, Kind::Failed, 1);
    assert!(result.remaining_rewards > 0);
    assert!(result.evidence.iter().any(|row| row["confirmed"] == true));
    assert!(result.evidence.iter().any(|row| row["unknown"] == true));
    assert_eq!(
        run.peer.mutations,
        vec![(13524, json!({"type":1})), (13574, json!({"box_id":1})),]
    );
    assert_eq!(run.peer.coin, 30000);
    unknown(&settings, 1);
}

#[tokio::test]
async fn private_donation_step_wrong_missing_or_tailed_native_role_refuses_before_business() {
    for fault in [Fault::WrongRole, Fault::MissingRole, Fault::RoleTail] {
        let settings = Settings::new(json!({"do_donate":true,"claim":true}));
        let run = execute(&settings, Model::new(fault)).await;
        assert!(run.result.is_err(), "{fault:?}");
        assert_eq!(run.peer.commands, vec![(1199, json!({}))]);
        assert!(run.peer.mutations.is_empty());
        assert!(!settings.ledger().exists());
    }
}

#[tokio::test]
async fn private_donation_step_native_role_change_during_a_real_read_cannot_mutate() {
    let settings = Settings::new(json!({"do_donate":true,"claim":true}));
    let run = execute(&settings, Model::new(Fault::RoleDuringRead)).await;
    summary(&run, Kind::Failed, 0);
    assert_eq!(run.peer.barrier, Some("role-before-first-guild-reply"));
    assert_eq!(run.peer.guild_reads, 1);
    assert!(run.peer.mutations.is_empty());
    assert!(!settings.ledger().exists());
}

#[tokio::test]
async fn private_donation_step_cancel_before_entry_has_no_business_read_or_permit() {
    let settings = Settings::new(json!({"do_donate":true,"claim":true}));
    let run = execute(&settings, Model::new(Fault::CancelBefore)).await;
    assert!(run.result.is_err());
    assert!(run.operation_cancelled);
    assert_eq!(run.peer.commands, vec![(1199, json!({}))]);
    assert!(run.peer.mutations.is_empty());
    assert!(!settings.ledger().exists());
    assert!(!settings.legacy.join("unattended.lock").exists());
}

#[tokio::test]
async fn private_donation_step_cancel_after_actual_ack_keeps_unknown_attempt_without_retry() {
    let settings = Settings::new(json!({"do_donate":true,"claim":true}));
    let run = execute(&settings, Model::new(Fault::CancelAfterAck)).await;
    summary(&run, Kind::Failed, 0);
    assert!(run.operation_cancelled);
    assert_eq!(run.peer.barrier, Some("post-ack-read"));
    assert_eq!(run.peer.guild_reads, 3);
    assert_eq!(run.peer.mutations, vec![(13524, json!({"type":1}))]);
    unknown(&settings, 0);
}

#[tokio::test]
async fn private_donation_step_cancel_after_confirmed_prefix_returns_nonzero_done() {
    let settings = Settings::new(json!({"do_donate":true,"claim":true}));
    let run = execute(&settings, Model::new(Fault::CancelAfterPrefix)).await;
    let result = summary(&run, Kind::Failed, 1);
    assert!(run.operation_cancelled);
    assert_eq!(run.peer.barrier, Some("post-prefix-read"));
    assert_eq!(run.peer.guild_reads, 4);
    assert_eq!(run.peer.mutations, vec![(13524, json!({"type":1}))]);
    assert!(result.evidence.iter().any(|row| row["confirmed"] == true));
    let rows = rows(&settings.ledger());
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].state, "confirmed");
}

#[tokio::test]
async fn private_donation_step_original_settings_drift_while_read_awaits_stops_before_reserve() {
    let settings = Settings::new(json!({"do_donate":true,"claim":true}));
    let original = std::fs::read(settings.legacy.join("task_params.json")).unwrap();
    let run = execute(&settings, Model::new(Fault::SettingsDuringRead)).await;
    summary(&run, Kind::Failed, 0);
    assert_eq!(run.peer.barrier, Some("settings-before-first-guild-reply"));
    assert!(run.peer.changed_revision.is_some());
    assert_ne!(run.peer.changed_revision, settings.saved.revision);
    assert_eq!(run.peer.guild_reads, 1);
    assert!(run.peer.mutations.is_empty());
    assert!(!settings.ledger().exists());
    assert!(settings
        .admission
        .recheck_selected_settings(&settings.selected)
        .is_err());
    assert_eq!(
        std::fs::read(settings.legacy.join("task_params.json")).unwrap(),
        original
    );
}

#[tokio::test]
async fn private_donation_step_missing_original_folder_and_blocked_record_stop_before_native_reads()
{
    for missing in [false, true] {
        let mut settings = Settings::new(json!({"do_donate":true,"claim":true}));
        let blocked = json!({
            "schema":1,"enabled":false,"roles":{(identity()):{
                "daily_state":"done","daily_day":"2020-01-01",
                "daily_blocked":{"donate":"unknown"},
            }},
        });
        if missing {
            settings.source.take().unwrap().close().unwrap();
        } else {
            std::fs::write(
                settings.legacy.join("unattended.json"),
                serde_json::to_vec(&blocked).unwrap(),
            )
            .unwrap();
        }
        let run = execute(&settings, Model::new(Fault::None)).await;
        assert!(run.result.is_err());
        assert_eq!(run.peer.commands, vec![(1199, json!({}))]);
        assert!(run.peer.mutations.is_empty());
        assert!(!settings.ledger().exists());
        if !missing {
            assert_eq!(
                serde_json::from_slice::<Value>(
                    &std::fs::read(settings.legacy.join("unattended.json")).unwrap(),
                )
                .unwrap(),
                blocked
            );
        } else {
            assert!(!settings.legacy.exists());
        }
    }
}

#[tokio::test]
async fn private_donation_step_original_pending_permit_is_retained_before_native_reads() {
    let settings = Settings::new(json!({"do_donate":true,"claim":true}));
    let journal = EconomicJournal::new(&settings.ledger(), &identity()).unwrap();
    let quote = Quote::donation(
        &selected(),
        Guild::new(9, "ns_300").unwrap(),
        NOW,
        Revisions::new(
            Rules::bundled().unwrap().revision(),
            settings.saved.revision.as_deref(),
            None,
        )
        .unwrap(),
        &json!({"business":{"fixture":true},"resources":{"fixture":true}}),
    )
    .unwrap();
    let _original_live = journal.reserve(quote).unwrap();
    let before = std::fs::read(settings.ledger()).unwrap();
    let run = execute(&settings, Model::new(Fault::None)).await;
    assert!(run.result.is_err());
    assert_eq!(run.peer.commands, vec![(1199, json!({}))]);
    assert!(run.peer.mutations.is_empty());
    assert_eq!(std::fs::read(settings.ledger()).unwrap(), before);
    let rows = rows(&settings.ledger());
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].state, "reserved");
    assert!(rows[0].resolutions.is_empty());
}

#[tokio::test]
async fn private_donation_step_new_native_day_during_read_stops_original_scope() {
    let settings = Settings::new(json!({"do_donate":true,"claim":true}));
    let run = execute(&settings, Model::new(Fault::DayDuringRead)).await;
    summary(&run, Kind::Failed, 0);
    assert_eq!(run.peer.barrier, Some("day-before-first-guild-reply"));
    assert_eq!(run.peer.guild_reads, 1);
    assert!(run.peer.mutations.is_empty());
    assert!(!settings.ledger().exists());
}

#[tokio::test]
async fn private_donation_step_native_clock_eof_refuses_without_business_or_reconnect() {
    let settings = Settings::new(json!({"do_donate":true,"claim":true}));
    let run = execute(&settings, Model::new(Fault::ClockEof)).await;
    assert!(run.result.is_err());
    assert_eq!(run.peer.barrier, Some("clock-request"));
    assert_eq!(
        run.peer.commands,
        vec![(13518, json!({})), (1199, json!({}))]
    );
    assert_eq!(run.peer.guild_reads, 0);
    assert!(run.peer.mutations.is_empty());
    assert!(!settings.ledger().exists());
}

#[tokio::test]
async fn private_donation_step_real_business_read_eof_has_no_continuation_or_reservation() {
    let settings = Settings::new(json!({"do_donate":true,"claim":true}));
    let run = execute(&settings, Model::new(Fault::ReadEof)).await;
    summary(&run, Kind::Failed, 0);
    assert_eq!(run.peer.barrier, Some("first-guild-read"));
    assert_eq!(run.peer.guild_reads, 1);
    assert_eq!(
        run.peer.commands,
        vec![(1199, json!({})), (13518, json!({}))]
    );
    assert!(run.peer.mutations.is_empty());
    assert!(!settings.ledger().exists());
}

#[path = "clock_availability_tests.rs"]
mod clock_availability_tests;
