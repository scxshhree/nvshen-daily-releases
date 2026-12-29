#![cfg(windows)]
use super::*;
use crate::{codec::Field, economic_callers::ExecutionAdmission, settings::Store};
use std::path::PathBuf;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const NOW: i64 = 1793621877;
const WAIT: Duration = Duration::from_secs(12);
const WORKSPACE_SETTINGS: &str = "settings-v1.protected";
const WORKSPACE_ACCOUNTS: &str = "accounts-v1.json";
#[derive(Clone, Copy, PartialEq, Eq)]
enum Fault {
    None,
    Unknown,
    UnknownSecond,
    Contradictory,
    Role,
    Day,
    Revision,
    CancelAfterAck,
    IdlePush,
    AfterHandoffRole,
    AfterHandoffDay,
    AfterHandoffBinding,
}

fn defaults(fields: &[Field]) -> Value {
    fields
        .iter()
        .map(|field| {
            (
                field.name.clone(),
                match field.kind.as_str() {
                    "string" => json!(""),
                    "array" => json!([]),
                    _ => json!(0),
                },
            )
        })
        .collect()
}
fn frame(command: u16, patch: Value) -> Vec<u8> {
    let codec = Codec::bundled().unwrap();
    let fields = &codec.schema.recv[&command.to_string()];
    let mut value = defaults(fields);
    value
        .as_object_mut()
        .unwrap()
        .extend(patch.as_object().unwrap().clone());
    codec::frame(command, &codec::encode_fields(fields, &value, 0).unwrap()).unwrap()
}
fn state(free: u8, paid: u8) -> State {
    State {
        fast_combat_num: paid,
        fast_combat_max: 3,
        auto_num: 0,
        auto_num_max: 3,
        is_auto_combat: 0,
        fast_combat_add_time: 0,
        fast_combat_w_num: 0,
        fast_combat_p_num: 0,
        fast_combat_free_num: free,
        is_holiday: 0,
    }
}
fn bag(quantity: u32) -> Value {
    let codec = Codec::bundled().unwrap();
    let item = &codec.schema.recv["10500"]
        .iter()
        .find(|field| field.name == "item_list")
        .unwrap()
        .fields;
    let rows = if quantity > 0 {
        let mut row = defaults(item);
        row["id"] = json!(42);
        row["base_id"] = json!(10004);
        row["quantity"] = json!(quantity);
        vec![row]
    } else {
        vec![]
    };
    json!({"volume":100,"open_times":0,"item_list":rows})
}
async fn request(peer: &mut TcpStream) -> Option<(u16, Value)> {
    let size = match peer.read_u32().await {
        Ok(size) => size as usize,
        Err(_) => return None,
    };
    assert!((2..=65536).contains(&size));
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

struct Run {
    summary: ResultSummary,
    commands: Vec<u16>,
    source: tempfile::TempDir,
    _destination: tempfile::TempDir,
    journal_path: PathBuf,
    identity: String,
    public: Option<Value>,
}
impl Run {
    fn writes(&self) -> usize {
        self.commands
            .iter()
            .filter(|command| **command == 13004)
            .count()
    }
    fn database(&self) -> rusqlite::Connection {
        rusqlite::Connection::open(&self.journal_path).unwrap()
    }
    fn states(&self) -> Vec<String> {
        let db = self.database();
        let mut stmt = db
            .prepare("SELECT state FROM quickbattle_actions ORDER BY rowid")
            .unwrap();
        stmt.query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap()
    }
}

async fn run_inner(options: Value, free: u8, vouchers: u32, fault: Fault, public: bool) -> Run {
    run_inner295(options, free, vouchers, fault, public, None).await
}

async fn run_inner295(
    options: Value,
    free: u8,
    vouchers: u32,
    fault: Fault,
    public: bool,
    arena: Option<Value>,
) -> Run {
    run_with_source(options, free, vouchers, fault, public, Source::Legacy(arena)).await
}

enum Source {
    Legacy(Option<Value>),
    PartialLegacy,
    Workspace(Option<Value>),
}

fn workspace_accounts(path: &std::path::Path) -> (crate::accounts::Snapshot, crate::accounts::AccountGuard) {
    use crate::accounts::{Binding, NewAccount, Store as Accounts};
    use crate::login::Channel;

    let accounts = Accounts::new(path.to_path_buf());
    let mut revision = None;
    for account in ["fixture", "rebound"] {
        let mut row = NewAccount::temporary(account.into(), "synthetic-password".into(), Channel::Gjx);
        row.binding = Some(Binding {rid:7, server_id:"ns_300".into(), name:"Fixture".into()});
        revision = accounts.add(revision.as_deref(), row).unwrap().revision;
    }
    let saved = accounts.snapshot().unwrap();
    let id = saved.accounts.iter().find(|row| row.account == "fixture").unwrap().id.clone();
    let selection = accounts.select_batch(saved.revision.as_deref(), std::slice::from_ref(&id)).unwrap();
    let guard = selection.guard_for(&id).unwrap().unwrap();
    (saved, guard)
}

async fn run_with_source(
    options: Value,
    free: u8,
    vouchers: u32,
    fault: Fault,
    public: bool,
    origin: Source,
) -> Run {
    let source = tempfile::tempdir().unwrap();
    let destination = tempfile::tempdir().unwrap();
    let workspace = matches!(&origin, Source::Workspace(_));
    let settings_path = destination.path().join(if workspace {
        WORKSPACE_SETTINGS
    } else {
        "settings.protected"
    });
    let store = Store::new(settings_path.clone());
    let (saved, journal_dir) = match origin {
        Source::Workspace(budget) => {
            let initial = store.create_local_workspace(None).unwrap();
            let mut editable = options.clone();
            let hidden = editable.as_object_mut().unwrap().remove("dry_run");
            let mut saved = store
                .save_task(initial.revision.as_deref(), "fastcombat", editable)
                .unwrap();
            if let Some(budget) = budget {
                saved = store.save_care(saved.revision.as_deref(), None, budget).unwrap();
            }
            if let Some(dry_run) = hidden {
                store
                    .inject_external_change_for_test(saved.revision.as_deref(), |document| {
                        document["params"]["fastcombat"]["dry_run"] = dry_run;
                    })
                    .unwrap();
                saved = store.snapshot().unwrap();
            }
            (saved, destination.path().join("legacy"))
        }
        legacy @ (Source::Legacy(_) | Source::PartialLegacy) => {
            let partial = matches!(&legacy, Source::PartialLegacy);
            let mut params = json!({"fastcombat":options});
            if let Source::Legacy(Some(arena)) = legacy {
                params["arena"] = arena;
            }
            std::fs::write(
                source.path().join("task_params.json"),
                serde_json::to_vec(&params).unwrap(),
            )
            .unwrap();
            let mut care = crate::care::defaults();
            care["spending"]["reserve"] = json!(0);
            std::fs::write(
                source.path().join("unattended_settings.json"),
                serde_json::to_vec(&care).unwrap(),
            )
            .unwrap();
            let saved = store.import_folder(None, source.path()).unwrap();
            if partial {
                let next = source.path().join("partial");
                std::fs::create_dir(&next).unwrap();
                std::fs::write(next.join("gui_state.json"), br#"{"checked":["fastcombat"]}"#).unwrap();
                std::fs::write(next.join("unattended.lock"), b"").unwrap();
                let saved = store.import_folder(saved.revision.as_deref(), &next).unwrap();
                (saved, next)
            } else {
                (saved, source.path().to_path_buf())
            }
        }
    };
    let protected = std::fs::read(&settings_path).unwrap();
    let account_path = destination.path().join(WORKSPACE_ACCOUNTS);
    let (account_snapshot, account_guard) = if workspace {
        let (snapshot, guard) = workspace_accounts(&account_path);
        (Some(snapshot), Some(guard))
    } else {
        (None, None)
    };
    let original = ExecutionAdmission::load(
        &store,
        saved.revision.as_deref(),
        &destination.path().join("free-rewards-v1.sqlite3"),
    )
    .unwrap();
    let (session, mut actor, mut peer, scope, _) = close_diagnostic_tests::seeded_actor().await;
    actor.heartbeat_interval = Duration::from_secs(3600);
    if public {
        peer.write_all(&frame(
            10302,
            json!({
                "lev":80,"coin":90000,"gold":5000,"red_gold":0,"activity":0,
            }),
        ))
        .await
        .unwrap();
        tokio::time::timeout(WAIT, actor.stream.readable())
            .await
            .unwrap()
            .unwrap();
        actor.drain_scope_input().unwrap();
    }
    let role = crate::login::gateway::Role {
        rid: 7,
        server_id: "ns_300".into(),
        name: "Fixture".into(),
        level: 80,
    };
    let clock = actor
        .native_clock
        .as_ref()
        .unwrap()
        .observation(actor.session_nonce)
        .unwrap();
    let admission = if public {
        None
    } else {
        Some(
            original
                .quickbattle_origin("fixture", "gjx", &role, &session, &scope, &clock, account_guard.as_ref())
                .unwrap(),
        )
    };
    let identity = crate::spending::identity("fixture", "gjx", role.rid, &role.server_id).unwrap();
    crate::transport::recruit_native_read::action::reverse127_clock_origin(
        if options["buy_50"]==true {"quick-paid"}else{"quick-free"},u32::try_from(NOW).unwrap(),
        actor.native_clock.as_ref().unwrap().sampled_at_for_test(),
    );
    crate::transport::recruit_native_read::action::reverse127_prepare(
        if options["buy_50"]==true {"quick-paid"}else{"quick-free"},&journal_dir,
    ).await;
    let cancel = CancellationToken::new();
    let wire_cancel = cancel.clone();
    let revision = saved.revision.clone();
    if matches!(fault, Fault::AfterHandoffRole | Fault::AfterHandoffDay) {
        set_after_handoff(Some(Box::new(move |actor, _| {
            let mut bytes = if fault == Fault::AfterHandoffDay {
                frame(1199, json!({"time":NOW+86400}))
            } else {
                frame(
                    10301,
                    json!({"rid":8,"srv_id":"ns_300","name":"Other","lev":80}),
                )
            };
            while let Some(packet) =
                take_buffered_packet(&mut bytes, &actor.codec, &mut actor.sequence)
                    .map_err(|error| format!("{error:?}"))?
            {
                actor
                    .remember(packet)
                    .map_err(|error| format!("{error:?}"))?;
            }
            Ok(())
        })));
    }
    if fault == Fault::AfterHandoffBinding {
        let saved = account_snapshot.unwrap();
        let path = account_path.clone();
        set_after_handoff(Some(Box::new(move |_, _| {
            use crate::accounts::{Binding, Store as Accounts};
            use crate::login::Channel;

            let row = saved.accounts.iter().find(|row| row.account == "fixture").unwrap();
            Accounts::new(path.clone()).bind(
                saved.revision.as_deref(), &row.id, "fixture", Channel::Gjx,
                Binding {rid:8, server_id:"ns_300".into(), name:"Other".into()},
            ).map_err(|error| error.to_string())?;
            Ok(())
        })));
    }
    let server = tokio::spawn(async move {
        let mut current = state(free, 0);
        let mut quantity = vouchers;
        let mut gold = 5000u32;
        let mut commands = Vec::new();
        let mut reads = 0usize;
        let mut writes = 0usize;
        loop {
            let incoming = tokio::time::timeout(WAIT, request(&mut peer))
                .await
                .unwrap();
            let Some((command, value)) = incoming else {
                break;
            };
            if command == 1197 {
                continue;
            }
            commands.push(command);
            let mut response = match command {
                1199 => frame(1199, json!({"time":crate::transport::recruit_native_read::action::reverse127_peer_clock().map(i64::from).unwrap_or(NOW)})),
                13006 => {
                    reads += 1;
                    frame(13006, serde_json::to_value(&current).unwrap())
                }
                10500 => frame(10500, bag(quantity)),
                10300 => frame(
                    10302,
                    json!({"lev":80,"coin":90000,"gold":gold,"red_gold":0,"activity":0}),
                ),
                13004 => {
                    assert_eq!(value, json!({}));
                    writes += 1;
                    if fault == Fault::Unknown || fault == Fault::UnknownSecond && writes == 2 {
                        break;
                    }
                    if fault != Fault::Contradictory {
                        if current.fast_combat_free_num > 0 {
                            current.fast_combat_free_num -= 1;
                        } else if quantity > 0 {
                            quantity -= 1;
                        } else {
                            assert_eq!(current.fast_combat_num, 0);
                            current.fast_combat_num = 1;
                            gold -= 50;
                        }
                    }
                    let mut bytes = frame(13004, json!({"code":1,"msg":"ok"}));
                    if fault == Fault::IdlePush {
                        bytes.extend(frame(13007, json!({"type":1})));
                    }
                    if fault == Fault::CancelAfterAck {
                        wire_cancel.cancel();
                    }
                    bytes
                }
                other => panic!("unexpected quick-battle fixture command {other}"),
            };
            if command == 13006 && reads == 1 {
                match fault {
                    Fault::Role => response.extend(frame(
                        10301,
                        json!({
                            "rid":8,"srv_id":"ns_300","name":"Other","lev":80
                        }),
                    )),
                    Fault::Day => response.extend(frame(1199, json!({"time":NOW+86400}))),
                    Fault::Revision => {
                        store.inject_external_change_for_test(revision.as_deref(),|document| {document["params"]["fastcombat"]["times"]=json!(0);}).unwrap();
                    }
                    _ => {}
                }
            }
            if peer.write_all(&response).await.is_err() {
                break;
            }
        }
        commands
    });
    let actor = tokio::spawn(actor.run());
    let (summary, public) = if public {
        let copy = Session {
            messages: session.messages.clone(),
            stop: session.stop.clone(),
            connected: session.connected.clone(),
            activity_epoch: session.activity_epoch.clone(),
            inventory_epoch: session.inventory_epoch.clone(),
            clock_sequence: session.clock_sequence.clone(),
            role_sequence: session.role_sequence.clone(),
            session_nonce: session.session_nonce,
            diagnostic: session.diagnostic.clone(),
        };
        let (mut batch, history) =
            crate::login::service::LoginService::quickbattle_public39_fixture(
                copy,
                original,
                destination.path(),
                account_guard,
            )
            .await;
        let public = json!({"batch":batch,"history":history});
        assert_eq!(batch.results.len(), 1);
        (batch.results.remove(0), Some(public))
    } else {
        (
            session
                .run_quickbattle(admission.unwrap(), &cancel)
                .await
                .unwrap(),
            None,
        )
    };
    set_after_handoff(None);
    session.close().await;
    tokio::time::timeout(WAIT, actor).await.unwrap().unwrap();
    let commands = tokio::time::timeout(WAIT, server).await.unwrap().unwrap();
    assert!(commands
        .iter()
        .all(|command| [1199, 13006, 10500, 10300, 13004].contains(command)));
    if workspace && fault != Fault::Revision {
        assert_eq!(std::fs::read(&settings_path).unwrap(), protected);
    }
    Run {
        summary,
        commands,
        source,
        _destination: destination,
        journal_path: journal_dir.join("diamond_spending.sqlite3"),
        identity,
        public,
    }
}

async fn run(options: Value, free: u8, vouchers: u32, fault: Fault) -> Run {
    run_inner(options, free, vouchers, fault, false).await
}

pub(in crate::transport) async fn arena_pending295(
    arena: Value,
) -> (tempfile::TempDir, tempfile::TempDir) {
    let output = run_inner295(
        json!({"times":1,"buy_50":false}), 1, 0, Fault::Unknown, false, Some(arena),
    ).await;
    assert_eq!(output.writes(), 1);
    assert_eq!(output.summary.done, 0);
    assert_ne!(output.summary.kind, Kind::Completed);
    assert_eq!(output.states(), ["attempted"]);
    assert_eq!(output.database().query_row::<u32, _, _>(
        "SELECT COUNT(*) FROM sqlite_master WHERE name='entries'", [], |row| row.get(0),
    ).unwrap(), 0);
    (output.source, output._destination)
}

pub(crate) async fn reverse127_case(paid:bool)->(tempfile::TempDir,tempfile::TempDir) {
    let output=run(json!({"times":1,"buy_50":paid}),if paid{0}else{1},0,Fault::None).await;
    assert_eq!(output.writes(),0);
    assert_eq!(output.summary.done,0);
    assert_ne!(output.summary.kind,Kind::Completed);
    (output.source,output._destination)
}

#[tokio::test]
async fn native_free_and_owned_voucher_uses_have_durable_independent_receipts() {
    let free = run(json!({"times":1,"buy_50":false}), 2, 0, Fault::None).await;
    assert_eq!(
        free.summary.kind,
        Kind::Completed,
        "{}",
        free.summary.detail
    );
    assert_eq!(free.summary.done, 1);
    assert_eq!(free.writes(), 1);
    assert_eq!(free.states(), ["confirmed"]);
    let item = run(json!({"times":1,"buy_50":false}), 0, 2, Fault::None).await;
    assert_eq!(
        item.summary.kind,
        Kind::Completed,
        "{}",
        item.summary.detail
    );
    assert_eq!(item.summary.done, 1);
    assert_eq!(item.states(), ["confirmed"]);
    for result in [free, item] {
        assert_eq!(
            result
                .database()
                .query_row(
                    "SELECT COUNT(*) FROM sqlite_master WHERE name='entries'",
                    [],
                    |row| row.get::<_, i64>(0)
                )
                .unwrap(),
            0
        );
    }
}

#[tokio::test]
async fn quickbattle_partial_import_keeps_free_and_voucher_but_does_not_charge_diamonds() {
    let result = run_with_source(
        json!({"times":3,"buy_50":true}), 1, 1, Fault::None, true, Source::PartialLegacy,
    ).await;
    assert_eq!(result.summary.kind, Kind::Completed);
    assert_eq!(result.summary.done, 2);
    assert_eq!(result.commands.iter().filter(|command| **command == 13004).count(), 2);
    assert_eq!(result.states(), ["confirmed", "confirmed"]);
    assert!(result.summary.detail.contains("未购买"));
}

#[tokio::test]
async fn quickbattle_local_workspace_confirms_free_and_voucher_without_legacy_purchase_default() {
    let result = run_with_source(
        json!({"times":2}), 1, 1, Fault::None, true, Source::Workspace(None),
    ).await;
    assert_eq!(result.summary.kind, Kind::Completed, "{}", result.summary.detail);
    assert_eq!(result.writes(), 2);
    assert_eq!(result.states(), ["confirmed", "confirmed"]);
    let evidence = result.summary.evidence.iter()
        .filter(|value| value["quickbattleSettled"] == true)
        .map(|value| value["mode"].as_str().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(evidence, ["free", "voucher"]);
    assert_eq!(result.database().query_row::<u32, _, _>(
        "SELECT COUNT(*) FROM sqlite_master WHERE name='entries'", [], |row| row.get(0),
    ).unwrap(), 0);
    assert!(!result._destination.path().join("legacy/task_params.json").exists());
}

#[tokio::test]
async fn quickbattle_local_workspace_missing_or_zero_budget_keeps_free_and_voucher() {
    let mut no_quick_spend = crate::care::defaults();
    no_quick_spend["spending"]["categories"]["quickbattle"] = json!(0);
    for budget in [None, Some(no_quick_spend)] {
        let result = run_with_source(
            json!({"times":2,"buy_50":true}), 1, 1, Fault::None, true, Source::Workspace(budget),
        ).await;
        assert_eq!(result.summary.kind, Kind::Completed, "{}", result.summary.detail);
        assert_eq!(result.writes(), 2);
        assert_eq!(result.states(), ["confirmed","confirmed"]);
        assert!(result.summary.detail.contains("未购买"));
        assert_eq!(result.database().query_row::<u32, _, _>(
            "SELECT COUNT(*) FROM sqlite_master WHERE name='entries'", [], |row| row.get(0),
        ).unwrap(), 0);
    }
}

#[tokio::test]
async fn quickbattle_local_workspace_preview_leaves_journal_and_receipt_directory_absent() {
    let preview = run_with_source(
        json!({"times":2,"dry_run":true}), 1, 1, Fault::None, true, Source::Workspace(None),
    ).await;
    assert_eq!(preview.summary.kind, Kind::Queried, "{}", preview.summary.detail);
    assert_eq!(preview.writes(), 0);
    assert!(!preview.journal_path.exists());
    assert!(!preview.journal_path.parent().unwrap().join("quick_battle_receipts").exists());
}

#[tokio::test]
async fn quickbattle_local_workspace_unknown_second_use_blocks_same_role_new_alias() {
    let result = run_with_source(
        json!({"times":2,"buy_50":false}), 1, 1, Fault::UnknownSecond, true, Source::Workspace(None),
    ).await;
    assert_eq!(result.summary.kind, Kind::Failed, "{}", result.summary.detail);
    assert_eq!(result.summary.done, 1);
    assert_eq!(result.writes(), 2);
    assert_eq!(result.states(), ["confirmed", "attempted"]);
    assert_eq!(result.public.as_ref().unwrap()["batch"]["remaining"], json!(["resources"]));
    let store = Store::new(result._destination.path().join(WORKSPACE_SETTINGS));
    let saved = store.snapshot().unwrap();
    let admission = ExecutionAdmission::load(&store, saved.revision.as_deref(),
        &result._destination.path().join("free-rewards-v1.sqlite3")).unwrap();
    let before = std::fs::read(&result.journal_path).unwrap();
    assert!(admission.quickbattle_public_preflight("rebound", "gjx", 7, "ns_300").is_err());
    admission.quickbattle_public_preflight("rebound", "gjx", 8, "ns_300").unwrap();
    assert_eq!(std::fs::read(&result.journal_path).unwrap(), before);
}

#[tokio::test]
async fn quickbattle_local_workspace_paid_route_uses_exact_fifty_and_keeps_unknown() {
    for (fault, kind, attempt, spent) in [
        (Fault::None, Kind::Completed, "confirmed", "confirmed"),
        (Fault::Unknown, Kind::Failed, "attempted", "accounted"),
    ] {
        let mut budget = crate::care::defaults();
        budget["spending"]["reserve"] = json!(0);
        let result = run_with_source(
            json!({"times":1,"buy_50":true}), 0, 0, fault, true, Source::Workspace(Some(budget)),
        ).await;
        assert_eq!(result.summary.kind, kind, "{}", result.summary.detail);
        assert_eq!(result.writes(), 1);
        assert_eq!(result.states(), [attempt]);
        let row: (i64, i64, String) = result.database()
            .query_row("SELECT reserved,spent,state FROM entries", [], |row|
                Ok((row.get(0)?, row.get(1)?, row.get(2)?))).unwrap();
        assert_eq!(row, (50, 50, spent.into()));
    }
}

#[tokio::test]
async fn quickbattle_local_workspace_transfer_preserves_confirmed_and_accounted_unknown() {
    use crate::accounts::Store as Accounts;

    const PASSWORD: &str = "synthetic-quickbattle-transfer";
    let mut budget = crate::care::defaults();
    budget["spending"]["reserve"] = json!(0);
    let result = run_with_source(
        json!({"times":1,"buy_50":true}), 1, 0, Fault::UnknownSecond, true,
        Source::Workspace(Some(budget)),
    ).await;
    assert_eq!(result.summary.kind, Kind::Failed);
    assert_eq!(result.summary.done, 1);
    assert_eq!(result.writes(), 2);
    assert_eq!(result.states(), ["confirmed", "attempted"]);
    let spend: (i64, i64, String) = result.database()
        .query_row("SELECT reserved,spent,state FROM entries", [], |row|
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))).unwrap();
    assert_eq!(spend, (50, 50, "accounted".into()));

    let root = result._destination.path();
    let accounts = Accounts::new(root.join(WORKSPACE_ACCOUNTS));
    let original_accounts = serde_json::to_value(accounts.snapshot().unwrap().accounts).unwrap();
    let original_settings = Store::new(root.join(WORKSPACE_SETTINGS)).snapshot().unwrap().params;
    let original_bytes = std::fs::read(&result.journal_path).unwrap();
    let mut sealed = Vec::new();
    let export = crate::migration::export(root, PASSWORD, |bytes| {
        sealed.extend_from_slice(bytes);
        Ok(())
    }).unwrap();
    assert_eq!(export.accounts, 2);
    assert!(export.original_device_must_remain_stopped);

    let recipient = tempfile::tempdir().unwrap();
    assert!(crate::migration::import(recipient.path(), &sealed, PASSWORD).unwrap().generation_changed);
    let active = crate::migration::generation::folder(recipient.path()).unwrap();
    let store = Store::new(active.join(WORKSPACE_SETTINGS));
    let saved = store.snapshot().unwrap();
    assert_eq!(saved.params, original_settings);
    assert_eq!(
        serde_json::to_value(Accounts::new(active.join(WORKSPACE_ACCOUNTS)).snapshot().unwrap().accounts).unwrap(),
        original_accounts,
    );
    let relocated = store.legacy_source().unwrap().unwrap().join("diamond_spending.sqlite3");
    assert_ne!(relocated, result.journal_path);
    assert_eq!(std::fs::read(&relocated).unwrap(), original_bytes);
    let restored = ExecutionAdmission::load(&store, saved.revision.as_deref(),
        &active.join("free-rewards-v1.sqlite3")).unwrap();
    assert_eq!(
        restored.quickbattle_public_preflight("rebound", "gjx", 7, "ns_300").unwrap_err(),
        crate::economic::Error::Pending.to_string(),
    );
    restored.quickbattle_public_preflight("rebound", "gjx", 8, "ns_300").unwrap();
    assert_eq!(std::fs::read(&result.journal_path).unwrap(), original_bytes);
    assert_eq!(std::fs::read(&relocated).unwrap(), original_bytes);
}

#[tokio::test]
async fn quickbattle_local_workspace_rebound_account_after_handoff_sends_nothing() {
    let result = run_with_source(
        json!({"times":1,"buy_50":false}), 1, 0, Fault::AfterHandoffBinding, true,
        Source::Workspace(None),
    ).await;
    assert_eq!(result.summary.kind, Kind::Failed, "{}", result.summary.detail);
    assert_eq!(result.summary.done, 0);
    assert_eq!(result.writes(), 0);
    assert_eq!(result.states(), ["attempted"]);
}

#[tokio::test]
async fn native_positive_times_limit_keeps_the_original_extra_first_fifty_use() {
    let result = run(json!({"times":2,"buy_50":true}), 2, 0, Fault::None).await;
    assert_eq!(
        result.summary.kind,
        Kind::Completed,
        "{}",
        result.summary.detail
    );
    assert_eq!(result.summary.done, 3);
    assert_eq!(result.writes(), 3);
    assert_eq!(result.states(), ["confirmed", "confirmed", "confirmed"]);
    let db = result.database();
    let debit: (i64, i64, String) = db
        .query_row("SELECT reserved,spent,state FROM entries", [], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })
        .unwrap();
    assert_eq!(debit, (50, 50, "confirmed".into()));
    assert_eq!(
        result
            .summary
            .evidence
            .iter()
            .filter(|row| row["quickbattleSettled"] == true)
            .count(),
        3
    );
}

#[tokio::test]
async fn zero_and_hidden_preview_do_not_query_assets_reserve_or_send() {
    let zero = run(json!({"times":0,"buy_50":true}), 2, 2, Fault::None).await;
    assert_eq!(zero.summary.kind, Kind::Skipped);
    assert!(zero.commands.is_empty());
    assert!(!zero.source.path().join("diamond_spending.sqlite3").exists());
    let preview = run(json!({"times":5,"dry_run":true}), 2, 2, Fault::None).await;
    assert_eq!(preview.summary.kind, Kind::Queried);
    assert_eq!(preview.writes(), 0);
    assert!(!preview.commands.contains(&10300));
    assert!(!preview
        .source
        .path()
        .join("diamond_spending.sqlite3")
        .exists());
}

#[tokio::test]
async fn exhaustion_preserves_false_and_never_buys_a_higher_tier() {
    let empty = run(
        json!({"times":5,"buy_50":false,"stop_on_empty":true}),
        0,
        0,
        Fault::None,
    )
    .await;
    assert_eq!(empty.summary.kind, Kind::Ready);
    assert_eq!(empty.writes(), 0);
    let strict = run(
        json!({"times":5,"buy_50":false,"stop_on_empty":false}),
        0,
        0,
        Fault::None,
    )
    .await;
    assert_eq!(strict.summary.kind, Kind::Failed);
    assert_eq!(strict.writes(), 0);
    let paid = run(json!({"times":5}), 0, 0, Fault::None).await;
    assert_eq!(paid.summary.kind, Kind::Completed);
    assert_eq!(paid.writes(), 1);
}

#[tokio::test]
async fn stale_role_revision_and_service_day_stop_before_any_mutation() {
    for fault in [Fault::Role, Fault::Revision, Fault::Day] {
        let result = run(json!({"times":1,"buy_50":false}), 2, 0, fault).await;
        assert_eq!(result.summary.kind, Kind::Failed);
        assert_eq!(result.writes(), 0);
        assert_eq!(result.summary.done, 0);
        assert!(!result
            .source
            .path()
            .join("diamond_spending.sqlite3")
            .exists());
    }
}

#[tokio::test]
async fn free_and_voucher_unknowns_remain_blocked_after_reopen() {
    for (free, items) in [(2, 0), (0, 2)] {
        let result = run(
            json!({"times":2,"buy_50":false}),
            free,
            items,
            Fault::Unknown,
        )
        .await;
        assert_eq!(result.summary.kind, Kind::Failed);
        assert_eq!(result.summary.done, 0);
        assert_eq!(result.writes(), 1);
        assert_eq!(result.states(), ["attempted"]);
        let journal = crate::economic::Journal::new(
            &result.source.path().join("diamond_spending.sqlite3"),
            &result.identity,
        )
        .unwrap();
        assert!(journal.quickbattle_preflight().is_err());
    }
}

#[tokio::test]
async fn unknown_small_debit_is_accounted_but_never_settled_or_replayed() {
    let result = run(json!({"times":5}), 0, 0, Fault::Unknown).await;
    assert_eq!(result.summary.kind, Kind::Failed);
    assert_eq!(result.summary.done, 0);
    assert_eq!(result.writes(), 1);
    assert_eq!(result.states(), ["attempted"]);
    let row: (String, i64) = result
        .database()
        .query_row("SELECT state,spent FROM entries", [], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .unwrap();
    assert_eq!(row, ("accounted".into(), 50));
    assert!(result
        .summary
        .observations
        .iter()
        .any(|row| row.detail.contains("待核实已按上限记账50钻")
            && row.detail.contains("确认支出0钻")));
    let batch = crate::tasks::Batch {
        role: crate::login::gateway::Role {
            rid: 7,
            server_id: "ns_300".into(),
            name: "Fixture".into(),
            level: 80,
        },
        generation: 1,
        resources: None,
        results: vec![result.summary],
        remaining: vec![],
        stop_reason: Some("unknown quick battle".into()),
        history_error: None,
        history_id: None,
        inventory: None,
        recruit180:Vec::new(),
    };
    let record = crate::history::Record::from_batch(&batch);
    assert!(record.results[0]
        .observations
        .iter()
        .any(|row| row.detail.contains("待核实已按上限记账50钻")));
    assert!(crate::economic::Journal::new(
        &result.source.path().join("diamond_spending.sqlite3"),
        &result.identity
    )
    .unwrap()
    .quickbattle_preflight()
    .is_err());
    let gate = crate::spending::Gate::new(
        &result.source.path().join("diamond_spending.sqlite3"),
        "fixture",
        "gjx",
        7,
        "ns_300",
        crate::spending::Policy::default(),
    )
    .unwrap();
    assert_eq!(
        gate.begin(
            "other",
            1,
            5000,
            NOW,
            crate::spending::Options {
                unlimited: true,
                allow_accounted_quickbattle: true,
                full_approval: false,
            }
        )
        .err(),
        Some(crate::spending::Error::Pending)
    );
}

#[tokio::test]
async fn role_or_day_change_after_commit_stops_the_actual_wire_and_retains_the_attempt() {
    for fault in [Fault::AfterHandoffRole, Fault::AfterHandoffDay] {
        let result = run(json!({"times":1,"buy_50":false}), 2, 0, fault).await;
        assert_eq!(result.summary.kind, Kind::Failed);
        assert_eq!(result.writes(), 0);
        assert_eq!(result.summary.done, 0);
        assert_eq!(result.states(), ["attempted"]);
    }
}

#[tokio::test]
async fn accepted_ack_without_transition_or_after_cancel_does_not_count_as_success() {
    for fault in [Fault::Contradictory, Fault::CancelAfterAck, Fault::IdlePush] {
        let result = run(json!({"times":2,"buy_50":false}), 2, 0, fault).await;
        assert_eq!(result.summary.kind, Kind::Failed);
        assert_eq!(result.summary.done, 0);
        assert_eq!(result.writes(), 1);
        assert_eq!(result.states(), ["attempted"]);
    }
}

#[tokio::test]
async fn public_single_session_routes_all_resource_modes_and_persists_real_results() {
    for (options, free, items, done) in [
        (json!({"times":1,"buy_50":false}), 2, 0, 1),
        (json!({"times":1,"buy_50":false}), 0, 2, 1),
        (json!({"times":2,"buy_50":true}), 2, 0, 3),
    ] {
        let result = run_inner(options, free, items, Fault::None, true).await;
        assert_eq!(
            result.summary.kind,
            Kind::Completed,
            "{}",
            result.summary.detail
        );
        assert_eq!(result.summary.done, done);
        assert_eq!(result.writes(), done);
        assert!(result.states().iter().all(|state| state == "confirmed"));
        let public = result.public.as_ref().unwrap();
        assert!(public["batch"]["resources"].is_object());
        assert_eq!(public["batch"]["remaining"], json!([]));
        assert!(public["batch"]["stopReason"].is_null());
        assert!(public["batch"]["historyError"].is_null());
        assert!(public["batch"]["historyId"].is_string());
        assert_eq!(
            public["history"]["rows"][0]["results"][0]["task"],
            "fastcombat"
        );
        assert_eq!(public["history"]["rows"][0]["results"][0]["done"], done);
        let steps = public["history"]["rows"][0]["steps"].as_array().unwrap();
        assert_eq!(steps.iter().map(|row| (row["task"].as_str().unwrap(), row["phase"].as_str().unwrap()))
            .collect::<Vec<_>>(), [("fastcombat","started"), ("fastcombat","completed"),
                                  ("resources","started"), ("resources","completed")]);
        assert_eq!(steps[1]["detail"], result.summary.detail);
        assert_eq!(steps[3]["detail"], format!("资源查询完成（{} 项）",
            public["history"]["rows"][0]["resourcesQueried"]));
        assert!(
            public["history"]["rows"][0]["results"][0]["observations"][0]["detail"].is_string()
        );
        assert!(!result
            ._destination
            .path()
            .join("diamond_spending.sqlite3")
            .exists());
    }
}

#[tokio::test]
async fn public_saved_zero_and_hidden_preview_preserve_the_following_resource_task() {
    for (row, kind) in [
        (
            json!({"times":0,"buy_50":false,"stop_on_empty":false}),
            Kind::Skipped,
        ),
        (json!({"times":5,"dry_run":true}), Kind::Queried),
    ] {
        let result = run_inner(row, 2, 2, Fault::None, true).await;
        assert_eq!(result.summary.kind, kind);
        assert_eq!(result.summary.done, 0);
        assert_eq!(result.writes(), 0);
        assert!(!result.commands.contains(&10300));
        assert!(!result
            .source
            .path()
            .join("diamond_spending.sqlite3")
            .exists());
        let public = result.public.as_ref().unwrap();
        assert!(public["batch"]["resources"].is_object());
        assert_eq!(public["batch"]["remaining"], json!([]));
    }
}

#[tokio::test]
async fn public_unknown_paid_attempt_stops_tail_and_preserves_accounted_history_after_reload() {
    let result = run_inner(json!({"times":5}), 0, 0, Fault::Unknown, true).await;
    assert_eq!(result.summary.kind, Kind::Failed);
    assert_eq!(result.summary.done, 0);
    assert_eq!(result.writes(), 1);
    assert_eq!(result.states(), ["attempted"]);
    let public = result.public.as_ref().unwrap();
    assert!(public["batch"]["resources"].is_null());
    assert_eq!(public["batch"]["remaining"], json!(["resources"]));
    assert!(public["batch"]["stopReason"].is_string());
    let history = &public["history"]["rows"][0];
    let steps = history["steps"].as_array().unwrap();
    assert_eq!(steps.len(), 2);
    assert_eq!(steps[0]["task"], "fastcombat");
    assert_eq!(steps[0]["phase"], "started");
    assert_eq!(steps[1]["task"], "fastcombat");
    assert_eq!(steps[1]["phase"], "pending");
    assert_eq!(history["verification"][0]["writeResultUnknown"], true);
    assert!(public["history"]["rows"][0]["results"][0]["observations"]
        .as_array()
        .unwrap()
        .iter()
        .any(|row| row["detail"]
            .as_str()
            .is_some_and(|detail| detail.contains("待核实已按上限记账50钻"))));
    let store = Store::new(result._destination.path().join("settings.protected"));
    let saved = store.snapshot().unwrap();
    let fresh = ExecutionAdmission::load(
        &store,
        saved.revision.as_deref(),
        &result._destination.path().join("free-rewards-v1.sqlite3"),
    )
    .unwrap();
    assert!(fresh
        .quickbattle_public_preflight("fixture", "gjx", 7, "ns_300")
        .is_err());
}
