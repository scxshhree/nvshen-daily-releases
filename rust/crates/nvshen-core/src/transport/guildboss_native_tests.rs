//! Real loopback socket and original Store/Account/Authority/SQLite definitions.
//! Authored here; root must compile and execute these exact identities.
use super::*;
use crate::transport::guildboss::Report;
fn frame(command: u16, patch: Value) -> Vec<u8> {
    let codec = Codec::bundled().unwrap();
    let value = data(command, patch);
    let body =
        crate::codec::encode_fields(&codec.schema.recv[&command.to_string()], &value, 0).unwrap();
    crate::codec::frame(command, &body).unwrap()
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Fault {
    None,
    NoProgress,
    DoubleCount,
    SecondDoubleCount,
    MissingReady,
    LostSweepReply,
    SourceAfterAck,
    Rotate,
    CancelAck,
    ForeignRole,
    WalletDip,
    LateRosterFirst,
    LateRosterLast,
    LateQuotaFirst,
    LateOrdinaryFirst,
    GroupedRoster,
    EmptyRoster,
    PartialRoster,
}
async fn fixture_guild(options: Value) -> Fixture {
    fixture_guild_source(options, false).await
}
async fn fixture_guild_source(options: Value, local: bool) -> Fixture {
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("legacy");
    let settings = Store::new(root.path().join("settings.protected"));
    if local {
        let saved = settings.create_local_workspace(None).unwrap();
        settings.save_task(saved.revision.as_deref(), "guildboss", options).unwrap();
    } else {
        fs::create_dir(&source).unwrap();
        fs::write(
            source.join("task_params.json"),
            serde_json::to_vec(&json!({"guildboss":options})).unwrap(),
        )
        .unwrap();
        fs::write(source.join("unattended.lock"), b"").unwrap();
        settings.import_folder(None, &source).unwrap();
    }
    let mut care = crate::care::defaults();
    care["spending"]["reserve"] = json!(0);
    let snapshot = settings.snapshot().unwrap();
    settings
        .save_care(snapshot.revision.as_deref(), None, care)
        .unwrap();
    let dir = root.path().join("accounts");
    fs::create_dir(&dir).unwrap();
    let accounts = dir.join("accounts.protected");
    let store = AccountStore::new(accounts.clone());
    let mut row = NewAccount::temporary(
        "recruit71".into(),
        "synthetic-password".into(),
        Channel::Gjx,
    );
    row.binding = Some(Binding {
        rid: 7,
        server_id: "ns_300".into(),
        name: "Fixture".into(),
    });
    store.add(None, row).unwrap();
    Fixture::bind(root, source, accounts, settings, Purpose::Manual).await
}
struct World {
    daily_sign_failure:bool,
    epoch: u32,
    rid: u32,
    count: u32,
    bought: u32,
    progress: u32,
    dps: u32,
    gold: u32,
    fid: u32,
    pending_fight: bool,
    lobby_wallet: Option<Value>,
}
impl World {
    fn new() -> Self {
        Self {
            daily_sign_failure:false,
            epoch: NOW,
            rid: 7,
            count: 2,
            bought: 0,
            progress: 0,
            dps: 100,
            gold: 10000,
            fid: 92,
            pending_fight: false,
            lobby_wallet: None,
        }
    }
    fn read(&self, c: u16, start: Instant) -> Vec<u8> {
        match c {
            14100 if self.daily_sign_failure=>frame(14100,json!({"day":1,"status":3})),
            1199 => frame(1199, json!({"time":self.epoch+start.elapsed().as_secs() as u32})),
            10300 => {
                let mut wallet = self.lobby_wallet.clone().unwrap_or_else(|| json!({"red_gold":0}));
                wallet["gold"] = json!(self.gold);
                let level = wallet["lev"].as_u64().unwrap_or(80);
                let mut b = frame(
                    10301,
                    json!({"rid":self.rid,"srv_id":"ns_300","name":"Fixture","lev":level}),
                );
                b.extend(frame(10302, wallet));
                b
            }
            10400 => frame(
                10400,
                json!({"quest_list":[{"id":90013,"finish":u32::from(self.progress>=3),
                "progress":[{"id":1,"finish":u32::from(self.progress>=3),"value":self.progress,"target_val":3}]}]}),
            ),
            21300 => frame(
                21300,
                json!({"fid":self.fid,"count":self.count,"buy_count":self.bought,
                "info":[{"boss_id":9301,"hp":100}],"combat_info":[{"boss_id":9301,"dps":self.dps}]}),
            ),
            20030 => frame(20030, json!({"is_in_combat":0})),
            11211 => frame(
                11211,
                json!({"type":4,"formation_type":1,"hallows_id":7,
                "pos_info":(1..=6).map(|id|json!({"pos":id,"id":id})).collect::<Vec<_>>()}),
            ),
            11025 | 11000 => {
                let partners = (1..=6)
                    .map(|id| {
                        let mut h = owned(c, id);
                        h["bid"] = json!(10000 + id);
                        h["power"] = json!(1000 - id);
                        h
                    })
                    .collect::<Vec<_>>();
                frame(c, json!({"num":6,"partners":partners}))
            }
            _ => panic!("unexpected guildboss read/control {c}"),
        }
    }
}
#[derive(Default)]
struct GuildTrace {
    commands: Vec<u16>,
    attempts: Vec<Value>,
    at_wire: Vec<Value>,
    roster_last: Option<Instant>,
    roster_next: Option<Duration>,
}
fn guild_records(path: &Path) -> Vec<Value> {
    if !path.exists() {
        return Vec::new();
    }
    let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let exists: bool = db
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='guildboss_attempts_v1')",
            [],
            |r| r.get(0),
        )
        .unwrap();
    if !exists {
        return Vec::new();
    }
    let mut s = db
        .prepare("SELECT record_json FROM guildboss_attempts_v1 ORDER BY rowid")
        .unwrap();
    s.query_map([], |r| r.get::<_, String>(0))
        .unwrap()
        .map(|r| serde_json::from_str(&r.unwrap()).unwrap())
        .collect()
}
async fn serve_guild(
    peer: &mut TcpStream,
    world: &mut World,
    fault: Fault,
    cancel: &CancellationToken,
    start: Instant,
    source: &Path,
) -> GuildTrace {
    let mut trace = GuildTrace::default();
    loop {
        let mut head = [0u8; 4];
        let read = tokio::time::timeout(Duration::from_secs(185), peer.read_exact(&mut head))
            .await
            .expect("guildboss peer beyond original180s scope");
        if read.is_err() {
            break;
        }
        let len = u32::from_be_bytes(head) as usize;
        assert!((2..16 * 1024 * 1024).contains(&len));
        let mut body = vec![0; len];
        if peer.read_exact(&mut body).await.is_err() {
            break;
        }
        let c = u16::from_be_bytes(body[..2].try_into().unwrap());
        if c == 1197 {
            continue;
        }
        trace.commands.push(c);
        if trace.roster_next.is_none() {
            if let Some(at)=trace.roster_last {trace.roster_next=Some(at.elapsed());}
        }
        let request = Request111 {
            command: c,
            body: body[2..].to_vec(),
            complete: true,
            signature: needs_signature(c),
        };
        let values = decoded(&request);
        assert!(
            ![21303, 21304, 21305, 21307, 21312, 20060, 20062, 11212].contains(&c),
            "unrequested guild reward/buy/skip/save command"
        );
        if matches!(c, 21308 | 21317) {
            assert_eq!(values["boss_id"], 9301);
            let rows = guild_records(&source.join("diamond_spending.sqlite3"));
            assert!(!rows.is_empty());
            assert_eq!(rows.last().unwrap()["state"], "wire_entered");
            trace.at_wire.push(rows.last().unwrap().clone());
            trace.attempts.push(values.clone());
            if c == 21308 {
                assert_eq!(values["formation_type"], 1);
                assert_eq!(values["hallows_id"], 7);
                assert_eq!(values["pos_info"].as_array().unwrap().len(), 6);
                assert!(world.count > 0);
                world.count -= 1;
                world.pending_fight = true;
                let mut b = frame(21308, json!({"code":1,"msg":""}));
                b.extend(frame(20027, json!({"combat_type":9})));
                peer.write_all(&b).await.unwrap();
            } else {
                if world.count > 0 {
                    world.count -= 1;
                } else {
                    assert_eq!(world.bought, 0);
                    world.bought = 1;
                    world.gold -= 20;
                }
                if fault != Fault::NoProgress {
                    world.progress += 1;
                }
                if fault == Fault::Rotate {
                    world.fid += 1;
                }
                if fault == Fault::LostSweepReply {
                    peer.shutdown().await.unwrap();
                    break;
                }
                peer.write_all(&frame(21317,json!({"code":1,"do_count":if fault==Fault::DoubleCount||fault==Fault::SecondDoubleCount&&trace.attempts.len()==2 {2}else {1},"all_dps":123}))).await.unwrap();
            }
            if fault == Fault::SourceAfterAck {
                equal_replace(&source.join("task_params.json"));
            }
            if fault == Fault::WalletDip {
                let mut bytes = frame(10305, json!({"assets":[{"label":3,"val":world.gold-20}]}));
                bytes.extend(frame(
                    10305,
                    json!({"assets":[{"label":3,"val":world.gold}]}),
                ));
                peer.write_all(&bytes).await.unwrap();
            }
            if fault == Fault::CancelAck {
                cancel.cancel();
            }
            if fault == Fault::ForeignRole {
                world.rid = 99;
            }
            continue;
        }
        if world.pending_fight {
            match c {
                20001 => {
                    let mut b = Vec::new();
                    if fault != Fault::MissingReady {
                        b.extend(frame(20001, json!({"code":1,"msg":""})));
                    }
                    b.extend(frame(20002, json!({"combat_type":9})));
                    peer.write_all(&b).await.unwrap();
                    continue;
                }
                20019 => {
                    peer.write_all(&frame(20004, json!({"combat_type":9})))
                        .await
                        .unwrap();
                    continue;
                }
                20005 => {
                    world.pending_fight = false;
                    world.progress += 1;
                    world.dps = 100;
                    peer.write_all(&frame(20006, json!({"combat_type":9,"result":0})))
                        .await
                        .unwrap();
                    continue;
                }
                _ => {}
            }
        }
        if c == 10958 {
            continue;
        }
        if cancel.is_cancelled() {
            continue;
        }
        let delayed = match (fault,c) {
            (Fault::LateRosterFirst,11025) | (Fault::LateRosterLast,11025)
            | (Fault::LateQuotaFirst,21300) | (Fault::LateOrdinaryFirst,10400) => true,
            _ => false,
        };
        if c==11025 && fault==Fault::EmptyRoster {continue;}
        if c==11025 && fault==Fault::PartialRoster {
            let bytes=world.read(c,start);
            if peer.write_all(&bytes[..3]).await.is_err(){break;}
            continue;
        }
        if c==11025 && matches!(fault,Fault::LateRosterFirst|Fault::LateRosterLast) {
            let end=crate::transport::guildboss::query_test_deadline(c);
            tokio::time::sleep_until(end-Duration::from_secs(2)).await;
            // A real unsolicited native clock frame uses this same peer epoch;
            // no captured sample is edited or rebound to the time of selection.
            if peer.write_all(&world.read(1199,start)).await.is_err(){break;}
        }
        if c==11025 && matches!(fault,Fault::GroupedRoster|Fault::LateRosterLast) {
            let end=crate::transport::guildboss::query_test_deadline(c);
            if fault==Fault::LateRosterLast {
                tokio::time::sleep_until(end-Duration::from_millis(650)).await;
            }
            let group=|first:u32|frame(c,json!({"num":3,"partners":(first..first+3).map(|id|{
                let mut h=owned(c,id);h["bid"]=json!(10000+id);h["power"]=json!(1000-id);h
            }).collect::<Vec<_>>()}));
            if peer.write_all(&group(1)).await.is_err(){break;}
            if fault==Fault::LateRosterLast {
                tokio::time::sleep_until(end-Duration::from_millis(150)).await;
            }else{tokio::time::sleep(Duration::from_millis(400)).await;}
            if peer.write_all(&group(4)).await.is_err(){break;}
            trace.roster_last=Some(Instant::now());
            continue;
        }
        if delayed {
            let end=crate::transport::guildboss::query_test_deadline(c);
            tokio::time::sleep_until(end-Duration::from_millis(150)).await;
        }
        if peer.write_all(&world.read(c, start)).await.is_err(){break;}
        if world.lobby_wallet.is_some()
            && trace.commands.ends_with(&[21317, 1199, 10400, 21300, 20030, 10300, 1199])
        {
            break;
        }
    }
    trace
}

pub(in crate::transport) fn lobby_guildboss_options() -> (&'static str, Value) {
    ("guildboss", json!({"want":1,"buy_limit":0,"dry_run":false}))
}

pub(in crate::transport) async fn lobby_guildboss_peer(
    peer: &mut TcpStream, started: Instant, source: &Path, rid: u32, wallet: Value,
) -> Value {
    let mut world = World::new();
    world.rid = rid;
    world.count = 1;
    world.progress = 2;
    world.gold = u32::try_from(wallet["gold"].as_u64().unwrap()).unwrap();
    world.lobby_wallet = Some(wallet);
    let trace = serve_guild(peer, &mut world, Fault::None, &CancellationToken::new(), started, source).await;
    assert_eq!(trace.attempts.len(), 1, "{:?}", trace.commands);
    assert_eq!(trace.commands.iter().filter(|&&command| command == 21317).count(), 1);
    assert_eq!((world.count, world.progress, world.bought), (0, 3, 0));
    let wallet = world.lobby_wallet.unwrap();
    assert_eq!(wallet["gold"], world.gold);
    wallet
}

pub(in crate::transport) fn assert_lobby_guildboss_receipts(journal: &Path) {
    let rows = guild_records(journal);
    let [row] = rows.as_slice() else { panic!("expected one guild boss receipt: {}", rows.len()) };
    assert_eq!(row["state"], "complete");
    assert_eq!(row["before"]["options"]["buy_limit"], 0);
    assert!(ledger(journal).is_empty());
}

struct GuildRun {
    report: Result<Report, Error>,
    trace: GuildTrace,
    fixture: Fixture,
}
pub(crate) async fn native_journal_directory(pending: bool) -> tempfile::TempDir {
    let mut world = World::new();
    world.progress = 2;
    world.count = 1;
    let run = run_guild(
        fixture_guild(json!({"want":1,"buy_limit":0})).await,
        world,
        if pending {
            Fault::DoubleCount
        } else {
            Fault::None
        },
    )
    .await;
    assert_eq!(run.trace.attempts.len(), 1);
    assert_eq!(run.report.unwrap().pending, pending);
    let Fixture {
        root, authority, ..
    } = run.fixture;
    drop(authority);
    root
}
#[path = "guildboss_care_tests.rs"]
mod care;
async fn run_guild(mut fixture: Fixture, mut world: World, fault: Fault) -> GuildRun {
    let actor = fixture.actor.take().unwrap();
    let mut peer = fixture.peer.take().unwrap();
    let cancel = CancellationToken::new();
    let queued = async {
        let r = fixture.authority.guildboss(&cancel).await;
        fixture.authority.close().await;
        r
    };
    let server = serve_guild(
        &mut peer,
        &mut world,
        fault,
        &cancel,
        fixture.native_started,
        &fixture.source,
    );
    let (report, (), trace) = tokio::join!(queued, actor.run(), server);
    GuildRun {
        report,
        trace,
        fixture,
    }
}
#[tokio::test]
async fn guildboss_local_workspace_manual_entry_keeps_native_battle_without_purchase_opt_in() {
    let fixture = fixture_guild_source(json!({"want":3,"buy_limit":1}), true).await;
    let Fixture {root, source, accounts, settings:_, authority, actor, peer, native_started} = fixture;
    let settings_path = root.path().join("settings.protected");
    let settings_before = fs::read(&settings_path).unwrap();
    let accounts_before = fs::read(&accounts).unwrap();
    let (service, execution, _http) = authority.arena315_into_service().await;
    let mut peer = peer.unwrap();
    let mut world = World::new();
    world.dps = 0;
    let cancel = CancellationToken::new();
    let active = async {
        let batch = service
            .run_admitted_tasks(vec!["guildboss".into()], 7, 7, "ns_300".into(), execution)
            .await;
        service.disconnect().await;
        batch.unwrap()
    };
    let (batch, (), trace) = tokio::join!(
        active,
        actor.unwrap().run(),
        serve_guild(&mut peer, &mut world, Fault::None, &cancel, native_started, &source)
    );
    assert_eq!(batch.results.len(), 1);
    let result = &batch.results[0];
    assert_eq!(result.kind, crate::free_rewards::Kind::Deferred, "{}", result.detail);
    assert_eq!(result.done, 2);
    let evidence = &result.evidence[0];
    assert_eq!(evidence["fought"], 1);
    assert_eq!(evidence["swept"], 1);
    assert_eq!(evidence["bought"], 0);
    assert_eq!(evidence["gold"], 0);
    assert_eq!(trace.attempts.len(), 2);
    let journal = source.join("diamond_spending.sqlite3");
    let rows = guild_records(&journal);
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().all(|row| row["state"] == "complete" && row["before"]["options"]["buy_limit"] == 0));
    assert!(ledger(&journal).is_empty());
    let saved = Store::new(settings_path.clone()).snapshot().unwrap();
    assert_eq!(saved.params["guildboss"]["buy_limit"], 1);
    assert!(!source.join("task_params.json").exists());
    assert_eq!(fs::read(settings_path).unwrap(), settings_before);
    assert_eq!(fs::read(accounts).unwrap(), accounts_before);
}

#[tokio::test]
async fn guildboss_local_workspace_manual_entry_uses_free_attempts_then_confirms_one_twenty_diamond_purchase() {
    let fixture = fixture_guild_source(json!({"want":3,"buy_limit":1,"allow_local_paid":true}), true).await;
    let Fixture {root, source, accounts, settings:_, authority, actor, peer, native_started} = fixture;
    let settings = root.path().join("settings.protected");
    let settings_before = fs::read(&settings).unwrap();
    let accounts_before = fs::read(&accounts).unwrap();
    let (service, execution, _) = authority.arena315_into_service().await;
    let mut world = World::new();
    let mut peer = peer.unwrap();
    let cancel = CancellationToken::new();
    let active = async {
        let batch = service.run_admitted_tasks(vec!["guildboss".into()], 7, 7, "ns_300".into(), execution).await;
        service.disconnect().await;
        batch.unwrap()
    };
    let (batch, (), trace) = tokio::join!(active, actor.unwrap().run(),
        serve_guild(&mut peer, &mut world, Fault::None, &cancel, native_started, &source));
    let result = &batch.results[0];
    assert_eq!(result.kind, crate::free_rewards::Kind::Completed, "{}", result.detail);
    assert_eq!(result.done, 3);
    assert_eq!(trace.attempts.len(), 3);
    assert_eq!((world.bought, world.gold), (1, 9980));
    let journal = source.join("diamond_spending.sqlite3");
    let rows = guild_records(&journal);
    assert_eq!(rows.len(), 3);
    assert!(rows.iter().all(|row| row["state"] == "complete"));
    assert!(rows[0]["before"]["policy"].is_null() && rows[1]["before"]["policy"].is_null());
    let entries = ledger(&journal);
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].category, "guildboss");
    assert_eq!((entries[0].reserved, entries[0].spent, entries[0].state.as_str()), (20, Some(20), "confirmed"));
    assert_eq!(fs::read(settings).unwrap(), settings_before);
    assert_eq!(fs::read(accounts).unwrap(), accounts_before);
}

#[tokio::test]
async fn guildboss_local_workspace_lost_purchase_reply_cannot_resend_under_another_account_next_day() {
    let fixture = fixture_guild_source(json!({"want":1,"buy_limit":1,"allow_local_paid":true}), true).await;
    let mut world = World::new();
    world.count = 0;
    let run = run_guild(fixture, world, Fault::LostSweepReply).await;
    assert!(run.report.unwrap().pending);
    assert_eq!(run.trace.attempts.len(), 1);
    let journal = run.fixture.journal();
    let receipts = guild_records(&journal);
    assert_eq!(receipts.len(), 1);
    assert_eq!(receipts[0]["state"], "wire_entered");
    let entries = ledger(&journal);
    assert_eq!(entries.len(), 1);
    assert_eq!((entries[0].reserved, entries[0].spent, entries[0].state.as_str()), (20, None, "pending"));

    let Fixture {root, source, accounts, settings, authority, ..} = run.fixture;
    drop(authority);
    let store = AccountStore::new(accounts);
    let original = store.snapshot().unwrap();
    let mut alias = NewAccount::temporary("guildboss-alias".into(), "synthetic-password".into(), Channel::Gjx);
    alias.binding = Some(Binding {rid:7, server_id:"ns_300".into(), name:"Fixture".into()});
    let added = store.add(original.revision.as_deref(), alias).unwrap();
    let id = added.accounts.iter().find(|row| row.account == "guildboss-alias").unwrap().id.clone();
    let guard = store.select_batch(added.revision.as_deref(), std::slice::from_ref(&id)).unwrap()
        .guard_for(&id).unwrap().unwrap();
    let saved = settings.snapshot().unwrap();
    let execution = ExecutionAdmission::load(&settings, saved.revision.as_deref(), &root.path().join("free-rewards-v1.sqlite3")).unwrap();
    let mut next = World::new();
    next.count = 0;
    next.epoch = NOW + 86400;
    let (session, mut actor, mut peer, scope, _) =
        crate::transport::close_diagnostic_tests::seeded_actor274(7, next.epoch).await;
    actor.heartbeat_interval = Duration::from_secs(600);
    let started = actor.native_clock.as_ref().unwrap().sampled_at_for_test();
    let clock = actor.native_clock.as_ref().unwrap().observation(session.scope_nonce()).unwrap();
    let role = crate::login::gateway::Role { rid:7, server_id:"ns_300".into(), name:"Fixture".into(), level:80 };
    let authority = Authority::selected_account274(&root.path().join("leases"), session, scope, clock,
        Constraints::role_day(), execution, guard, Purpose::Manual, role, "guildboss-alias").await;
    let cancel = CancellationToken::new();
    let retry = async {
        let report = authority.guildboss(&cancel).await;
        authority.close().await;
        report.unwrap()
    };
    let (report, (), trace) = tokio::join!(retry, actor.run(),
        serve_guild(&mut peer, &mut next, Fault::None, &cancel, started, &source));
    assert!(report.pending);
    assert!(trace.attempts.is_empty());
    assert_eq!(guild_records(&journal), receipts);
    assert_eq!(ledger(&journal), entries);
}

#[tokio::test]
async fn guildboss_local_workspace_lost_sweep_reply_stays_pending_on_reopen() {
    let fixture = fixture_guild_source(json!({"want":1,"buy_limit":1}), true).await;
    let first = run_guild(fixture, World::new(), Fault::LostSweepReply).await;
    assert!(first.report.unwrap().pending);
    assert_eq!(first.trace.attempts.len(), 1);
    let journal = first.fixture.journal();
    let receipts = guild_records(&journal);
    assert_eq!(receipts.len(), 1);
    assert_eq!(receipts[0]["state"], "wire_entered");
    assert_eq!(receipts[0]["before"]["options"]["buy_limit"], 0);
    assert!(ledger(&journal).is_empty());

    let Fixture {root, source, accounts, settings, authority, ..} = first.fixture;
    drop(authority);
    let reopened = Fixture::bind(root, source, accounts, settings, Purpose::Manual).await;
    let retry = run_guild(reopened, World::new(), Fault::None).await;
    assert!(retry.report.unwrap().pending);
    assert!(retry.trace.attempts.is_empty());
    assert_eq!(guild_records(&journal), receipts);
    assert!(ledger(&journal).is_empty());
}

#[tokio::test]
async fn guildboss_actual_tcp_two_free_then_atomic_first_twenty_diamond_sweep() {
    let run = run_guild(
        fixture_guild(json!({"want":3,"buy_limit":1})).await,
        World::new(),
        Fault::None,
    )
    .await;
    let report = run.report.unwrap();
    assert_eq!(
        (report.fought, report.swept, report.bought, report.gold),
        (0, 3, 1, 20)
    );
    assert!(report.daily_complete && report.goal_reached && !report.pending);
    assert_eq!(run.trace.attempts.len(), 3);
    let rows = guild_records(&run.fixture.journal());
    assert_eq!(rows.len(), 3);
    assert!(rows.iter().all(|r| r["state"] == "complete"));
    let entries = ledger(&run.fixture.journal());
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].category, "guildboss");
    assert_eq!(
        (
            entries[0].reserved,
            entries[0].spent,
            entries[0].state.as_str()
        ),
        (20, Some(20), "confirmed")
    );
}
#[tokio::test]
async fn guildboss_actual_tcp_first_daily_exception_preserves_saved_six_and_native_ready_playback()
{
    let mut world = World::new();
    world.dps = 0;
    let run = run_guild(
        fixture_guild(json!({"want":1,"buy_limit":0})).await,
        world,
        Fault::None,
    )
    .await;
    let report = run.report.unwrap();
    assert_eq!((report.fought, report.swept), (1, 0));
    assert!(!report.pending);
    assert_eq!(
        run.trace.commands.iter().filter(|c| **c == 21308).count(),
        1
    );
    assert!(
        run.trace.commands.contains(&20001)
            && run.trace.commands.contains(&20019)
            && run.trace.commands.contains(&20005)
    );
    assert!(!run
        .trace
        .commands
        .iter()
        .any(|c| [21312, 11212, 20060, 20062].contains(c)));
    assert!(ledger(&run.fixture.journal()).is_empty());
    assert_eq!(
        guild_records(&run.fixture.journal())[0]["state"],
        "complete"
    );
}
#[tokio::test]
async fn guildboss_actual_tcp_ack_without_progress_duplicate_count_rotation_and_missing_ready_remain_pending(
) {
    for fault in [
        Fault::NoProgress,
        Fault::DoubleCount,
        Fault::Rotate,
        Fault::MissingReady,
        Fault::WalletDip,
    ] {
        let mut world = World::new();
        if fault == Fault::MissingReady {
            world.dps = 0;
        }
        let run = run_guild(
            fixture_guild(json!({"want":3,"buy_limit":1})).await,
            world,
            fault,
        )
        .await;
        let report = run.report.unwrap();
        assert_eq!(report.fought + report.swept, 0);
        assert!(report.pending);
        assert_eq!(run.trace.attempts.len(), 1);
        let rows = guild_records(&run.fixture.journal());
        assert_eq!(rows.len(), 1);
        assert_ne!(rows[0]["state"], "complete");
        let old = rows;
        let mut fixture = run.fixture;
        let Fixture {
            root,
            source,
            accounts,
            settings,
            authority,
            ..
        } = fixture;
        drop(authority);
        fixture = Fixture::bind(root, source, accounts, settings, Purpose::Manual).await;
        let retry = run_guild(fixture, World::new(), Fault::None).await;
        assert!(retry.report.unwrap().pending);
        assert!(retry.trace.attempts.is_empty());
        assert_eq!(guild_records(&retry.fixture.journal()), old);
    }
}
#[tokio::test]
async fn guildboss_actual_tcp_explicit_zero_completed_daily_and_disabled_buy_never_send_extra_consumption(
) {
    for mode in 0..3 {
        let mut world = World::new();
        let mut options = json!({"want":3,"buy_limit":0});
        if mode == 0 {
            options["want"] = json!(0);
        }
        if mode == 1 {
            world.progress = 3;
        }
        if mode == 2 {
            world.progress = 2;
            world.count = 0;
        }
        let run = run_guild(fixture_guild(options).await, world, Fault::None).await;
        assert!(run.trace.attempts.is_empty());
        assert!(guild_records(&run.fixture.journal()).is_empty());
        assert!(ledger(&run.fixture.journal()).is_empty());
        let report = run.report.unwrap();
        assert!(!report.pending);
        if mode == 0 {
            assert!(run.trace.commands.is_empty());
            assert!(!run.fixture.journal().exists());
        }
        if mode == 1 {
            assert!(!run.trace.commands.contains(&21300));
        }
    }
}
#[tokio::test]
async fn guildboss_actual_tcp_retains_exact_legacy_paid_unknown_without_replay() {
    let fixture = fixture_guild(json!({"want":3,"buy_limit":1})).await;
    let folder = fixture.source.join("guildboss_paid_receipts");
    fs::create_dir(&folder).unwrap();
    let file = folder.join(format!(
        "{}.json",
        crate::legacy_giftcode::role_digest(7, "ns_300").unwrap()
    ));
    let raw=serde_json::to_vec(&json!({"schema":1,"role":[7,"ns_300"],"pending":{"day":1,"boss":9301,"max_gold":20,"before":{},"gold":10000}})).unwrap();
    fs::write(&file, &raw).unwrap();
    let run = run_guild(fixture, World::new(), Fault::None).await;
    assert!(run.report.unwrap().pending);
    assert!(run.trace.attempts.is_empty());
    assert_eq!(fs::read(file).unwrap(), raw);
}
#[tokio::test]
async fn guildboss_actual_tcp_source_replacement_after_ack_keeps_original_attempt_and_stops() {
    let run = run_guild(
        fixture_guild(json!({"want":3,"buy_limit":1})).await,
        World::new(),
        Fault::SourceAfterAck,
    )
    .await;
    let report = run.report.unwrap();
    assert!(report.pending);
    assert_eq!(report.fought + report.swept, 0);
    assert_eq!(run.trace.attempts.len(), 1);
    assert_ne!(
        guild_records(&run.fixture.journal())[0]["state"],
        "complete"
    );
}
#[tokio::test]
async fn guildboss_actual_sqlite_wait_rechecks_original_cancel_before_any_gameplay_bytes() {
    let mut fixture = fixture_guild(json!({"want":1,"buy_limit":0})).await;
    let journal = fixture.journal();
    let cancel = CancellationToken::new();
    let stop = cancel.clone();
    crate::transport::guildboss::set_sql_hook(Box::new(move || {
        let db = Connection::open(journal).unwrap();
        db.execute_batch("BEGIN EXCLUSIVE").unwrap();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            stop.cancel();
            std::thread::sleep(Duration::from_millis(100));
            db.execute_batch("ROLLBACK").unwrap();
        });
    }));
    let actor = fixture.actor.take().unwrap();
    let mut peer = fixture.peer.take().unwrap();
    let mut world = World::new();
    let queued = async {
        let r = fixture.authority.guildboss(&cancel).await;
        fixture.authority.close().await;
        r
    };
    let server = serve_guild(
        &mut peer,
        &mut world,
        Fault::None,
        &cancel,
        fixture.native_started,
        &fixture.source,
    );
    let (report, (), trace) = tokio::join!(queued, actor.run(), server);
    assert!(report.unwrap().pending);
    assert!(trace.attempts.is_empty());
    let rows = guild_records(&fixture.journal());
    assert_eq!(rows.len(), 1);
    assert_ne!(rows[0]["state"], "complete");
}

struct CommitChecksReset;
impl Drop for CommitChecksReset {
    fn drop(&mut self) {
        crate::transport::guildboss::clear_checks();
    }
}
async fn commit_cancel_fixture(complete: bool) -> GuildRun {
    let _reset = CommitChecksReset;
    let mut fixture = fixture_guild(json!({"want":1,"buy_limit":0})).await;
    let cancel = CancellationToken::new();
    let stopped = cancel.clone();
    crate::transport::guildboss::set_commit_check(complete, Box::new(move || stopped.cancel()));
    let actor = fixture.actor.take().unwrap();
    let mut peer = fixture.peer.take().unwrap();
    let mut world = World::new();
    let queued = async {
        let result = fixture.authority.guildboss(&cancel).await;
        fixture.authority.close().await;
        result
    };
    let server = serve_guild(
        &mut peer,
        &mut world,
        Fault::None,
        &cancel,
        fixture.native_started,
        &fixture.source,
    );
    let (report, (), trace) = tokio::join!(queued, actor.run(), server);
    GuildRun {
        report,
        trace,
        fixture,
    }
}
#[tokio::test]
async fn guildboss_actual_post_reservation_commit_cancel_recovers_owned_not_sent_without_gameplay()
{
    let run = commit_cancel_fixture(false).await;
    let report = run.report.unwrap();
    assert!(!report.pending);
    assert_eq!(report.fought + report.swept, 0);
    assert!(run.trace.attempts.is_empty());
    let rows = guild_records(&run.fixture.journal());
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["state"], "not_sent");
    assert!(ledger(&run.fixture.journal()).is_empty());
}
#[tokio::test]
async fn guildboss_actual_post_completion_commit_cancel_retains_confirmed_native_prefix_once() {
    let run = commit_cancel_fixture(true).await;
    let report = run.report.unwrap();
    assert!(!report.pending);
    assert_eq!((report.fought, report.swept), (0, 1));
    assert_eq!(report.facts.len(), 1);
    assert_eq!(run.trace.attempts.len(), 1);
    assert_eq!(
        guild_records(&run.fixture.journal())[0]["state"],
        "complete"
    );
}

#[tokio::test]
async fn guildboss_actual_preview_queries_native_targets_without_creating_original_diamond_journal()
{
    let run = run_guild(
        fixture_guild(json!({"want":3,"dry_run":true,"buy_limit":1})).await,
        World::new(),
        Fault::None,
    )
    .await;
    let report = run.report.unwrap();
    assert!(report.preview);
    assert!(!report.daily_complete);
    assert_eq!(report.fought + report.swept, 0);
    assert!(run.trace.attempts.is_empty());
    assert!(!run.fixture.journal().exists());
    assert!(!run
        .trace
        .commands
        .iter()
        .any(|c| [11211, 11025, 11000, 21308, 21317, 21312].contains(c)));
}

#[tokio::test]
async fn guildboss_actual_preview_can_read_native_state_while_exact_legacy_paid_pending_stays_unchanged(
) {
    let fixture = fixture_guild(json!({"want":3,"dry_run":true,"buy_limit":1})).await;
    let folder = fixture.source.join("guildboss_paid_receipts");
    fs::create_dir(&folder).unwrap();
    let path = folder.join(format!(
        "{}.json",
        crate::legacy_giftcode::role_digest(7, "ns_300").unwrap()
    ));
    let bytes=serde_json::to_vec(&json!({"schema":1,"role":[7,"ns_300"],"pending":{"day":1,"boss":9301,"max_gold":20,"gold":10000,"before":{}}})).unwrap();
    fs::write(&path, &bytes).unwrap();
    let run = run_guild(fixture, World::new(), Fault::None).await;
    let report = run.report.unwrap();
    assert!(report.pending && report.preview);
    assert!(!report.facts.is_empty());
    assert!(run.trace.commands.contains(&10400) && run.trace.commands.contains(&21300));
    assert!(run.trace.attempts.is_empty());
    assert_eq!(fs::read(path).unwrap(), bytes);
    assert!(!run.fixture.journal().exists());
}

#[tokio::test]
async fn guildboss_real_tcp_late_first_and_last_roster_groups_cannot_turn_deadline_into_quiet_or_send_gameplay() {
    for fault in [Fault::LateRosterFirst,Fault::LateRosterLast] {
        assert!(crate::transport::guildboss::take_quiet_rejections().is_empty());
        let mut world=World::new();world.dps=0;
        let run=run_guild(fixture_guild(json!({"want":1,"buy_limit":0})).await,world,fault).await;
        let report=run.report.unwrap();
        assert!(report.stopped.is_some());
        assert!(!report.pending && !report.goal_reached);
        assert!(run.trace.commands.contains(&11025));
        assert!(!run.trace.commands.iter().any(|c|[11000,21308,21317].contains(c)));
        assert!(run.trace.attempts.is_empty());
        assert!(guild_records(&run.fixture.journal()).is_empty());
        assert!(ledger(&run.fixture.journal()).is_empty());
        assert_eq!(crate::transport::guildboss::take_quiet_rejections(),vec![11025],
            "the real Actor must reach ready-at-deadline with insufficient quiet");
    }
}
#[tokio::test]
async fn guildboss_real_tcp_late_quota_and_ordinary_reply_cannot_bypass_six_second_query_quiet() {
    for (fault,command) in [(Fault::LateQuotaFirst,21300),(Fault::LateOrdinaryFirst,10400)] {
        assert!(crate::transport::guildboss::take_quiet_rejections().is_empty());
        let run=run_guild(fixture_guild(json!({"want":1,"buy_limit":0})).await,World::new(),fault).await;
        assert!(run.report.unwrap().stopped.is_some());
        assert!(!run.trace.commands.iter().any(|c|[21308,21317].contains(c)));
        assert!(run.trace.attempts.is_empty());
        assert!(guild_records(&run.fixture.journal()).is_empty());
        assert_eq!(crate::transport::guildboss::take_quiet_rejections(),vec![command]);
    }
}
#[tokio::test]
async fn guildboss_real_tcp_two_roster_groups_keep_full_six_and_six_hundred_milliseconds_after_last_group() {
    let mut world=World::new();world.dps=0;
    let run=run_guild(fixture_guild(json!({"want":1,"buy_limit":0})).await,world,Fault::GroupedRoster).await;
    let report=run.report.unwrap();
    assert_eq!((report.fought,report.swept),(1,0));assert!(!report.pending);
    assert_eq!(run.trace.attempts.len(),1);
    assert_eq!(run.trace.attempts[0]["pos_info"].as_array().unwrap().len(),6);
    assert!(run.trace.roster_next.expect("next native query")>=Duration::from_millis(600));
    assert!(!run.trace.commands.contains(&11000));
}
#[tokio::test]
async fn guildboss_real_tcp_empty_primary_roster_falls_back_but_partial_primary_never_does() {
    for fault in [Fault::EmptyRoster,Fault::PartialRoster] {
        let mut world=World::new();world.dps=0;
        let run=run_guild(fixture_guild(json!({"want":1,"buy_limit":0})).await,world,fault).await;
        let report=run.report.unwrap();
        if fault==Fault::EmptyRoster {
            assert!(run.trace.commands.contains(&11000));
            assert_eq!((report.fought,report.swept),(1,0),"stopped={:?}; pending={}; commands={:?}",report.stopped,report.pending,run.trace.commands);
            assert!(!report.pending);
        }else{
            assert!(report.stopped.is_some());
            assert!(!run.trace.commands.iter().any(|c|[11000,21308,21317].contains(c)));
            assert!(run.trace.attempts.is_empty());
            assert!(guild_records(&run.fixture.journal()).is_empty());
        }
    }
}

#[tokio::test]
async fn guildboss_current_source_reuses_full_fixed_set_and_keeps_publication_error_before_physical_error() {
    let fixture=fixture_guild(json!({"want":0,"buy_limit":0})).await;
    let saved=fixture.settings.snapshot().unwrap();let source=fixture.source.canonicalize().unwrap();
    let original=crate::settings::guildboss::Original::capture(&fixture.settings,saved.revision.as_deref(),Some(&source)).unwrap();
    original.current().unwrap();let params=source.join("task_params.json");let before=fs::read(&params).unwrap();
    let marker=source.join("task_params.json.publication-pending.json");fs::write(&marker,b"retained publication").unwrap();
    assert_eq!(original.current().unwrap_err(),"Protected settings publication is unresolved; original evidence was retained");
    assert_eq!(fs::read(&params).unwrap(),before);assert_eq!(fs::read(&marker).unwrap(),b"retained publication");
    fs::remove_file(marker).unwrap();original.current().unwrap();
    fs::rename(&params,source.join("retained-task-params")).unwrap();fs::write(&params,&before).unwrap();
    assert_eq!(original.current().unwrap_err(),"Original guildboss source/settings changed");
    assert_eq!(fs::read(&params).unwrap(),before);assert!(!fixture.journal().exists());
}

// Added definitions only. UNCOMPILED/UNRUN: root owns actual TCP/native gates.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
enum BossReadFault {Timeout,Cancel,Partial,Malformed,Eof}
#[inline(never)]
fn boss_reads_read_lifecycle(fault:BossReadFault)->std::pin::Pin<Box<dyn std::future::Future<Output=()>>> {
    Box::pin(boss_reads_read_lifecycle_inner(fault))
}
async fn boss_reads_read_lifecycle_inner(fault:BossReadFault) {
    
    let fixture=fixture_guild(json!({"want":1,"buy_limit":0})).await;
    let params=fs::read(fixture.source.join("task_params.json")).unwrap();
    let saved=fs::read(fixture.root.path().join("settings.protected")).unwrap();
    let accounts_saved=fs::read(&fixture.accounts).unwrap();
    let Fixture {root,source,accounts,settings:_,authority,actor,peer,native_started}=fixture;
    let(service,execution,_http)=authority.arena315_into_service().await;
    let actor=actor.unwrap();let observer=Observer {connected:actor.status.subscribe(),stop:actor.stop.clone(),
        activity_epoch:actor.activity_epoch.clone(),inventory_epoch:actor.inventory_epoch.clone(),diagnostic:actor.diagnostic.clone()};
    let mut peer=peer.unwrap();
    let active=async {
        let batch=service.run_admitted_tasks(vec!["guildboss".into()],7,7,"ns_300".into(),execution.clone()).await.unwrap();
        assert_eq!(batch.results.len(),1);assert_eq!(batch.results[0].task,"guildboss");
        assert_eq!(batch.results[0].done,0);assert_eq!(batch.results[0].kind,crate::free_rewards::Kind::Failed);
        tokio::time::timeout(Duration::from_secs(3),async {while observer.is_connected(){tokio::task::yield_now().await;}}).await.unwrap();
        assert!(!observer.is_connected());
        assert!(service.run_admitted_tasks(vec!["guildboss".into()],7,7,"ns_300".into(),execution).await.is_err());
        service.disconnect().await;
    };
    let scripted=async {
        let mut commands=Vec::new();let mut selected=false;
        loop {
            let mut head=[0u8;4];if tokio::time::timeout(Duration::from_secs(12),peer.read_exact(&mut head)).await.unwrap().is_err(){break;}
            let length=u32::from_be_bytes(head)as usize;assert!((2..16*1024*1024).contains(&length));
            let mut bytes=vec![0;length];peer.read_exact(&mut bytes).await.unwrap();
            let command=u16::from_be_bytes(bytes[..2].try_into().unwrap());if command==1197{continue;}
            let request=Request111 {command,body:bytes[2..].to_vec(),complete:true,signature:needs_signature(command)};
            assert_eq!(decoded(&request),json!({}));commands.push(command);
            if command==10400 {
                selected=true;let mut reply=World::new().read(10400,native_started);
                match fault {
                    BossReadFault::Timeout=>tokio::time::sleep(Duration::from_secs(7)).await,
                    BossReadFault::Cancel=>service.cancel(),
                    BossReadFault::Partial=>{
                        let mut partial=reply.clone();partial.extend([0u8,0,0]);peer.write_all(&partial).await.unwrap();
                        tokio::time::sleep(Duration::from_secs(7)).await;
                    },
                    BossReadFault::Malformed=>{
                        reply.push(0);let size=u32::from_be_bytes(reply[..4].try_into().unwrap())+1;reply[..4].copy_from_slice(&size.to_be_bytes());
                    },
                    BossReadFault::Eof=>{peer.shutdown().await.unwrap();},
                }
                // A completed old-command frame arrives only after the timeout,
                // cancellation or corrupted window; it cannot answer a new task.
                let _=peer.write_all(&reply).await;
                let mut one=[0u8;1];assert!(tokio::time::timeout(Duration::from_secs(3),peer.read(&mut one)).await.unwrap().map_or(true,|n|n==0));
                break;
            }
            let reply=match command {
                1199=>frame(1199,json!({"time":NOW+native_started.elapsed().as_secs()as u32})),
                10300=>{let mut value=frame(10301,json!({"rid":7,"srv_id":"ns_300","name":"Fixture","lev":80}));
                    value.extend(frame(10302,json!({"gold":10000,"red_gold":0})));value},
                _=>panic!("Unexpected pre-mutation guildboss request {command}"),
            };
            peer.write_all(&reply).await.unwrap();
        }
        assert!(selected);assert_eq!(commands.iter().filter(|c|**c==10400).count(),1);
        assert!(!commands.iter().any(|c|matches!(*c,21308|21317|21312|10515|13005)));
    };
    let((),(),())=tokio::join!(active,actor.run(),scripted);
    assert!(guild_records(&source.join("diamond_spending.sqlite3")).is_empty());
    let journal=source.join("diamond_spending.sqlite3");
    if journal.exists(){let db=Connection::open_with_flags(&journal,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        let has_entries:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='entries')",[],|r|r.get(0)).unwrap();
        if has_entries{assert_eq!(db.query_row::<u32,_,_>("SELECT COUNT(*) FROM entries",[],|r|r.get(0)).unwrap(),0);}}
    assert_eq!(fs::read(source.join("task_params.json")).unwrap(),params);
    assert_eq!(fs::read(root.path().join("settings.protected")).unwrap(),saved);assert_eq!(fs::read(accounts).unwrap(),accounts_saved);
}
#[tokio::test]
async fn boss_reads_first_native_read_timeout_closes_original_socket_before_late_reply_or_second_service_execution(){boss_reads_read_lifecycle(BossReadFault::Timeout).await;}
#[tokio::test]
async fn boss_reads_actual_read_then_service_cancel_closes_original_socket_without_mutation_or_native_attempt(){boss_reads_read_lifecycle(BossReadFault::Cancel).await;}
#[tokio::test]
async fn boss_reads_full_reply_with_partial_tcp_tail_closes_before_late_same_command_is_reused(){boss_reads_read_lifecycle(BossReadFault::Partial).await;}
#[tokio::test]
async fn boss_reads_malformed_native_read_closes_same_observer_and_preserves_original_source_and_settings(){boss_reads_read_lifecycle(BossReadFault::Malformed).await;}
#[tokio::test]
async fn boss_reads_peer_eof_during_native_read_closes_without_fabricating_unknown_mutation(){boss_reads_read_lifecycle(BossReadFault::Eof).await;}

#[tokio::test]
async fn boss_reads_two_completed_previews_keep_original_socket_usable_without_native_attempt_or_parameter_edits() {
    
    let fixture=fixture_guild(json!({"want":1,"buy_limit":0,"dry_run":true})).await;
    let params=fs::read(fixture.source.join("task_params.json")).unwrap();let saved=fs::read(fixture.root.path().join("settings.protected")).unwrap();
    let Fixture {root,source,accounts:_,settings:_,authority,actor,peer,native_started}=fixture;
    let(service,execution,http)=authority.arena315_into_service().await;http.repeat_first_pending_for_fixture(1);let actor=actor.unwrap();
    let observer=Observer {connected:actor.status.subscribe(),stop:actor.stop.clone(),activity_epoch:actor.activity_epoch.clone(),inventory_epoch:actor.inventory_epoch.clone(),diagnostic:actor.diagnostic.clone()};
    let mut peer=peer.unwrap();let mut world=World::new();let cancel=CancellationToken::new();
    let active=async {
        for _ in 0..2 {let batch=service.run_admitted_tasks(vec!["guildboss".into()],7,7,"ns_300".into(),execution.clone()).await.unwrap();
            assert_eq!(batch.results[0].done,0);assert_eq!(batch.results[0].kind,crate::free_rewards::Kind::Queried);assert!(observer.is_connected());}
        service.disconnect().await;
    };
    let((),(),trace)=tokio::join!(active,actor.run(),serve_guild(&mut peer,&mut world,Fault::None,&cancel,native_started,&source));
    let(remaining,requests)=http.completed();assert_eq!(remaining,0);assert_eq!(requests.len(),3);assert_eq!(requests[0],requests[2]);assert_ne!(requests[0],requests[1]);
    assert!(trace.attempts.is_empty());assert!(guild_records(&source.join("diamond_spending.sqlite3")).is_empty());
    assert_eq!(fs::read(source.join("task_params.json")).unwrap(),params);assert_eq!(fs::read(root.path().join("settings.protected")).unwrap(),saved);
}

#[path="bossrealm_r2_guildboss_post_lock_tests.rs"]mod bossrealm_r2_post_lock;

#[path="endless2_r2_guildboss_post_lock_tests.rs"]mod endless2_r2_post_lock;
