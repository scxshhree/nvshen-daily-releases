//! Real original Store/AccountGuard/Service/Actor/TCP/SQLite; no live game.
use super::*;
use crate::arena_team as teams;
// Native team-member layouts differ between overview, saved formations, matching
// and settlement. Build every recursive field from that command's bundled schema.
fn frame(command:u16,value:Value)->Vec<u8>{let codec=Codec::bundled().unwrap();let value=native(command,value);let body=crate::codec::encode_fields(&codec.schema.recv[&command.to_string()],&value,0).unwrap();assert_eq!(codec.decode(command,&body).unwrap().data,value);crate::codec::frame(command,&body).unwrap()}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TeamFault {
    None,
    Closed,
    Busy,
    MissingAck,
    MissingResult,
    WrongCount,
    NoCredit,
    GoldDip,
    ForeignRole,
    Source,
    Partial,
    Blocked,
    Resume,
    ForeignResume,
}
struct TeamWorld {
    task: teams::Task,
    rid: u32,
    now: u32,
    count: u32,
    done: u32,
    signed: bool,
    progress: bool,
    resume: bool,
    rounds: u32,
    claimed: bool,
    wallet: Value,
    bag: Vec<Value>,
}
impl TeamWorld {
    fn new(task: teams::Task) -> Self {
        Self {
            task,
            rid: 7,
            now: NOW,
            count: 1,
            done: 0,
            signed: false,
            progress: false,
            resume: false,
            rounds: 0,
            claimed: false,
            wallet: native(
                10302,
                json!({"lev":80,"gold":10000,"red_gold":100,"coin":20000,"energy":100,"energy_max":50000}),
            ),
            bag: Vec::new(),
        }
    }
    fn own(&self) -> Vec<Value> {
        vec![
            json!({"rid":self.rid,"sid":"ns_300","pos":1,"name":"Fixture","team_partner":[{"pos":1,"bid":10101}]}),
            json!({"rid":17,"sid":"ns_300","pos":2,"name":"Ally1","team_partner":[{"pos":1,"bid":10101}]}),
            json!({"rid":27,"sid":"ns_300","pos":3,"name":"Ally2","team_partner":[{"pos":1,"bid":10101}]}),
        ]
    }
    fn enemy(&self, fault: TeamFault) -> Vec<Value> {
        (0..3).map(|i|json!({"rid":8+i,"sid":"ns_301","pos":i+1,"name":if fault==TeamFault::Blocked{"demo_user"}else{"Target"},"team_partner":[{"pos":1,"bid":10102}]})).collect()
    }
    fn target(&self, fault: TeamFault) -> Value {
        json!({"tid":88,"srv_id":"ns_301","team_name":"Enemy","team_members":self.enemy(fault)})
    }
    fn awards(&self) -> Vec<Value> {
        vec![
            json!({"award_id":if self.task==teams::Task::Team{1}else{2},"status":if self.claimed{2}else{u8::from(self.done>0)}}),
        ]
    }
    fn panel(&self, started: Instant, fault: TeamFault) -> Value {
        if self.task == teams::Task::Team {
            json!({"tid":77,"srv_id":"ns_300","team_name":"Ours","team_power":100,"score":1000+self.done,"team_members":self.own(),"state":if fault==TeamFault::Closed{3}else{2},"end_time":86400-started.elapsed().as_secs(),"rank":1,"count":self.count,"do_count":2+self.done,"award_list":self.awards(),"is_sign":u8::from(self.signed)})
        } else {
            json!({"end_time":self.now+86400,"state":u8::from(fault!=TeamFault::Closed),"count":self.count,"buy_count":0,"team_members":self.own(),"award_list":self.awards(),"team_count":3})
        }
    }
    fn detail(&self) -> Value {
        json!({"tid":77,"srv_id":"ns_300","rid":self.rid,"sid":"ns_300","team_name":"Ours","arena_team_member":self.own(),"is_sign":u8::from(self.signed)})
    }
    fn init(&self, command: u16, fault: TeamFault) -> Vec<u8> {
        let own = json!({"owner_id":if fault==TeamFault::ForeignResume{99}else{self.rid},"owner_srv_id":"ns_300","group":1,"object_id":1});
        let enemy = json!({"owner_id":8,"owner_srv_id":"ns_301","group":2,"object_id":2});
        let mut v = json!({"combat_type":self.task.combat(),"actor_role_name":"Fixture","target_role_name":"Target","objects":[own,enemy]});
        if command == 20013 {
            v["action_count"] = json!(0);
        }
        frame(command, v)
    }
    fn settle(&mut self, fault: TeamFault) -> Vec<u8> {
        if fault != TeamFault::WrongCount && !self.resume {
            self.count -= 1;
        }
        self.done += 1;
        self.progress = false;
        self.resume = false;
        let (goal, other) = if self.task == teams::Task::Team {
            (3, 0)
        } else {
            (2, 0)
        };
        frame(
            self.task.settle(),
            if self.task == teams::Task::Team {
                json!({"result":1,"win_count":goal,"lose_count":other,"a_new_score":1000+self.done,"a_new_rank":1,"a_team_name":"Ours","a_team_members":self.own(),"b_team_name":"Enemy","b_team_members":self.enemy(TeamFault::None)})
            } else {
                json!({"result":1,"win_count":goal,"lose_count":other,"new_rank":1})
            },
        )
    }
    fn add_tokens(&mut self) {
        if let Some(row) = self.bag.iter_mut().find(|row| row["base_id"] == 80267) {
            row["quantity"] = json!(row["quantity"].as_u64().unwrap() + 450);
        } else {
            let id = self
                .bag
                .iter()
                .map(|row| u32::try_from(row["id"].as_u64().unwrap()).unwrap())
                .max()
                .unwrap_or(98)
                + 1;
            self.bag.push(item(10500, id, 80267, 450));
        }
    }
}
#[derive(Default)]
struct TeamTrace {
    commands: Vec<u16>,
    writes: Vec<(u16, Value)>,
    controls: Vec<u16>,
    partial: Vec<u16>,
}
async fn team_peer(
    peer: &mut TcpStream,
    w: &mut TeamWorld,
    fault: TeamFault,
    started: Instant,
    source: &Path,
) -> TeamTrace {
    team_peer_until(peer, w, fault, started, source, false).await
}

async fn team_peer_until(
    peer: &mut TcpStream,
    w: &mut TeamWorld,
    fault: TeamFault,
    started: Instant,
    source: &Path,
    handoff: bool,
) -> TeamTrace {
    let mut trace = TeamTrace::default();
    loop {
        let mut header = [0; 4];
        if tokio::time::timeout(Duration::from_secs(115), peer.read_exact(&mut header))
            .await
            .expect("original team battle watchdog")
            .is_err()
        {
            break;
        }
        let len = u32::from_be_bytes(header) as usize;
        assert!((2..16 * 1024 * 1024).contains(&len));
        let mut bytes = vec![0; len];
        let mut count = 0;
        while count < len {
            match peer.read(&mut bytes[count..]).await {
                Ok(0) | Err(_) => break,
                Ok(n) => count += n,
            }
        }
        if count < 2 {
            break;
        }
        let command = u16::from_be_bytes(bytes[..2].try_into().unwrap());
        if command == 1197 {
            assert_eq!(count, len);
            continue;
        }
        trace.commands.push(command);
        if count < len {
            trace.partial.push(command);
            break;
        }
        let values = decoded(&Request111 {
            command,
            body: bytes[2..].to_vec(),
            complete: true,
            signature: needs_signature(command),
        });
        if [27240, 27252, 27224, 29016, 29018, 29019, 29031].contains(&command) {
            trace.writes.push((command, values.clone()));
            if fault == TeamFault::MissingAck && command == w.task.fight_command() {
                continue;
            }
            if command == 29018 {
                assert_eq!(values, json!({}));
                continue;
            }
            let mut ack = json!({"code":1,"msg":"accepted"});
            match command {
                27240 => w.signed = true,
                29016 => {
                    ack = json!({"code":1,"msg":"matched","atk_team_members":w.own(),"def_team_members":w.enemy(fault),"end_time":w.now+started.elapsed().as_secs() as u32+60,"is_enter":0,"ref_count":0})
                }
                27252 | 29019 => {
                    w.progress = true;
                    w.rounds = 0;
                    if fault == TeamFault::Source {
                        equal_replace(&source.join("task_params.json"));
                    }
                }
                27224 | 29031 => {
                    assert_eq!(
                        values["id"],
                        if w.task == teams::Task::Team { 1 } else { 2 }
                    );
                    w.claimed = true;
                    ack["id"] = values["id"].clone();
                    if command == 29031 {
                        ack["award_list"] = json!(w.awards());
                    }
                    if fault != TeamFault::NoCredit {
                        if command == 27224 {
                            w.wallet["coin"] = json!(w.wallet["coin"].as_u64().unwrap() + 150000);
                            w.wallet["cluster_coin"] =
                                json!(w.wallet["cluster_coin"].as_u64().unwrap() + 300);
                        } else {
                            w.wallet["coin"] = json!(w.wallet["coin"].as_u64().unwrap() + 100000);
                            w.add_tokens();
                        }
                    }
                }
                _ => {}
            }
            let mut reply = frame(command, ack);
            if command == w.task.fight_command() {
                if fault == TeamFault::GoldDip {
                    reply.extend(frame(10305, json!({"assets":[{"label":3,"val":9999}]})));
                    reply.extend(frame(10305, json!({"assets":[{"label":3,"val":10000}]})));
                }
                if fault != TeamFault::MissingResult {
                    reply.extend(w.init(20027, fault));
                }
            }
            if peer.write_all(&reply).await.is_err() {
                break;
            }
            continue;
        }
        if [20001, 20028, 20019, 20005, 20022, 10958].contains(&command) {
            trace.controls.push(command);
            let mut reply = vec![];
            match command {
                20001 | 20028 => {
                    reply.extend(frame(command, json!({"code":1,"msg":"ready"})));
                    reply.extend(frame(
                        20002,
                        json!({"combat_type":w.task.combat(),"action_count":1}),
                    ));
                }
                20022 => reply.extend(frame(command, json!({"code":1}))),
                20019 => reply.extend(frame(
                    20004,
                    json!({"combat_type":w.task.combat(),"action_count":1}),
                )),
                20005 => {
                    w.rounds += 1;
                    reply.extend(frame(20006,json!({"combat_type":w.task.combat(),"result":1,"target_role_name":"Target"})));
                    if w.rounds < if w.task == teams::Task::Team { 3 } else { 2 } {
                        reply.extend(w.init(20027, fault));
                    } else {
                        reply.extend(w.settle(fault));
                    }
                }
                _ => {}
            }
            if !reply.is_empty() && peer.write_all(&reply).await.is_err() {
                break;
            }
            continue;
        }
        let reply = match command {
            1199 => frame(
                command,
                json!({"time":w.now+started.elapsed().as_secs()as u32}),
            ),
            10300 => {
                let mut r = frame(
                    10301,
                    json!({"rid":if w.done>0&&fault==TeamFault::ForeignRole{99}else{w.rid},"srv_id":"ns_300","name":"Fixture","lev":w.wallet["lev"]}),
                );
                r.extend(frame(10302, w.wallet.clone()));
                r
            }
            10500 => frame(
                command,
                json!({"volume":1000,"open_times":0,"item_list":w.bag}),
            ),
            10501..=10503 => frame(
                command,
                json!({"volume":1000,"open_times":0,"item_list":[]}),
            ),
            27220 | 29000 => frame(command, w.panel(started, fault)),
            27221 => frame(command, w.detail()),
            27251 => frame(command, json!({"rival_list":[w.target(fault)]})),
            20030 => frame(
                command,
                json!({"is_in_combat":u8::from(w.progress||fault==TeamFault::Busy)}),
            ),
            20060 => {
                assert_eq!(values, json!({"combat_type":w.task.combat()}));
                let mut r = frame(
                    command,
                    json!({"combat_type":w.task.combat(),"type":u8::from(w.resume)}),
                );
                if w.resume {
                    r.extend(w.init(20013, fault));
                }
                r
            }
            _ => panic!("unexpected team command {command}"),
        };
        if peer.write_all(&reply).await.is_err() {
            break;
        }
        // The post-claim proof uses a short snapshot. Hand off only after
        // the following full snapshot has also checked for remaining work.
        if handoff
            && w.claimed
            && w.count == 0
            && command == 1199
            && trace.commands.iter().rev().nth(1) == Some(&w.task.state_command())
        {
            break;
        }
    }
    trace
}
struct TeamRun {
    result: Result<crate::free_rewards::ResultSummary, String>,
    trace: TeamTrace,
    root: tempfile::TempDir,
    source: PathBuf,
    path: PathBuf,
    free: PathBuf,
    _seed: Option<tempfile::TempDir>,
}
async fn team_run(
    mut world: TeamWorld,
    fault: TeamFault,
    shared: Option<(PathBuf, PathBuf)>,
    dry: bool,
) -> TeamRun {
    if matches!(fault, TeamFault::Resume | TeamFault::ForeignResume) {
        world.resume = true;
        world.progress = true;
        world.signed = true;
    }
    let key = world.task.key();
    let seed = if shared.is_none() {
        Some(tempfile::tempdir().unwrap())
    } else {
        None
    };
    let (source_path, free) = shared.unwrap_or_else(|| {
        let s = seed.as_ref().unwrap();
        (
            s.path().join("legacy"),
            s.path().join("free-rewards-v1.sqlite3"),
        )
    });
    if !source_path.exists() {
        fs::create_dir(&source_path).unwrap();
        fs::write(source_path.join("task_params.json"),serde_json::to_vec(&json!({"arena":options235(0),key:{"times":1,"dry_run":dry,"buy":false,"opaque":{"null":null,"false":false,"zero":0}}})).unwrap()).unwrap();
        fs::write(source_path.join("all_roles.json"),serde_json::to_vec(&json!({"owned":{"roles":[{"rid":7,"srv":"ns_300","name":"Fixture"},{"rid":9,"srv":"ns_300","name":"OtherFixture"}]}})).unwrap()).unwrap();
        fs::write(source_path.join("unattended.lock"), b"").unwrap();
    }
    let f = fixture_as(
        json!({}),
        world.rid,
        world.now,
        Some((source_path, free.clone())),
        if seed.is_some() {
            "recruit71"
        } else {
            "team-role-alias"
        },
    )
    .await;
    let original = fs::read(f.source.join("task_params.json")).unwrap();
    let protected = fs::read(f.root.path().join("settings.protected")).unwrap();
    let Fixture {
        root,
        source,
        accounts: _,
        settings: _,
        authority,
        actor,
        peer,
        native_started,
    } = f;
    let (service, execution, http) = authority.arena315_into_service().await;
    let mut peer = peer.unwrap();
    let path = source.join("diamond_spending.sqlite3");
    let _reset = crate::transport::arena_team_native::HookReset;
    if fault == TeamFault::Partial {
        crate::transport::arena_team_native::partial_next(world.task.fight_command());
    }
    let rid = world.rid;
    let work = async {
        let r = service
            .run_admitted_tasks(vec![key.into()], 7, rid, "ns_300".into(), execution)
            .await
            .map(|mut b| {
                assert_eq!(b.results.len(), 1);
                b.results.remove(0)
            });
        service.disconnect().await;
        r
    };
    let (result, (), trace) = tokio::join!(
        Box::pin(work),
        Box::pin(actor.unwrap().run()),
        Box::pin(team_peer(
            &mut peer,
            &mut world,
            fault,
            native_started,
            &source
        ))
    );
    assert_eq!(http.completed().0, 0);
    assert_eq!(fs::read(source.join("task_params.json")).unwrap(), original);
    assert_eq!(
        fs::read(root.path().join("settings.protected")).unwrap(),
        protected
    );
    assert!(!trace.commands.iter().any(|c| [
        27225, 27228, 27229, 27235, 27242, 27250, 29001, 29005, 29017, 29022, 29030, 20008, 20062
    ]
    .contains(c)));
    TeamRun {
        result,
        trace,
        root,
        source,
        path,
        free,
        _seed: seed,
    }
}
fn team_rows(path: &Path) -> Vec<(String, String)> {
    if !path.exists() {
        return vec![];
    }
    let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let exists: bool = db
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='arena_team_attempts_v1')",
            [],
            |r| r.get(0),
        )
        .unwrap();
    if !exists {
        return vec![];
    }
    let mut q = db
        .prepare("SELECT id,record_json FROM arena_team_attempts_v1 ORDER BY rowid")
        .unwrap();
    let rows=q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .collect::<rusqlite::Result<Vec<_>>>()
        .unwrap();
    rows
}
fn team_states(rows: &[(String, String)]) -> Vec<String> {
    rows.iter()
        .map(|(_, s)| {
            serde_json::from_str::<Value>(s).unwrap()["state"]
                .as_str()
                .unwrap()
                .into()
        })
        .collect()
}

pub(in crate::transport) fn lobby_arena_team_pair_options() -> [(&'static str, Value); 2] {
    [teams::Task::Team, teams::Task::Many]
        .map(|task| (task.key(), json!({"times":1,"dry_run":false,"buy":false})))
}

pub(in crate::transport) async fn lobby_arena_team_pair_peer(
    peer: &mut TcpStream,
    started: Instant,
    source: &Path,
    rid: u32,
    now: u32,
    wallet: Value,
    bag: Vec<Value>,
) -> (Value, Vec<Value>) {
    let mut wallet = native(10302, wallet);
    let mut bag = bag;
    let gold = wallet["gold"].clone();
    let red_gold = wallet["red_gold"].clone();
    let initial_coin = wallet["coin"].as_u64().unwrap();
    let initial_cluster_coin = wallet["cluster_coin"].as_u64().unwrap();
    for (task, expected_writes, expected_rounds) in [
        (teams::Task::Team, &[27240, 27252, 27224][..], 3),
        (teams::Task::Many, &[29016, 29018, 29019, 29031][..], 2),
    ] {
        let mut world = TeamWorld::new(task);
        world.rid = rid;
        world.now = now;
        world.wallet = wallet;
        world.bag = bag;
        let trace = team_peer_until(peer, &mut world, TeamFault::None, started, source, true).await;
        assert_eq!(
            trace.writes.iter().map(|(command, _)| *command).collect::<Vec<_>>(),
            expected_writes,
            "{task:?}: {:?}",
            trace.commands,
        );
        assert_eq!(
            trace.controls.iter().filter(|&&command| command == 20005).count(),
            expected_rounds,
            "{task:?}"
        );
        assert!(world.claimed && world.count == 0);
        assert_eq!(trace.commands.last(), Some(&1199));
        assert!(trace.partial.is_empty());
        wallet = world.wallet;
        bag = world.bag;
    }
    assert_eq!(wallet["gold"], gold);
    assert_eq!(wallet["red_gold"], red_gold);
    assert_eq!(wallet["coin"], initial_coin + 250000);
    assert_eq!(wallet["cluster_coin"], initial_cluster_coin + 300);
    (wallet, bag)
}

pub(in crate::transport) fn assert_lobby_arena_team_pair_receipts(path: &Path) {
    let rows = team_rows(path);
    assert_eq!(rows.len(), 6);
    let expected = [
        ("Team", "Sign", json!({})),
        ("Team", "Challenge", json!({})),
        ("Team", "Chest", json!({"1":150000,"30":300})),
        ("Many", "Match", json!({})),
        ("Many", "Challenge", json!({})),
        ("Many", "Chest", json!({"1":100000,"80267":450})),
    ];
    for ((_, row), (task, kind, credits)) in rows.iter().zip(expected) {
        let record: Value = serde_json::from_str(row).unwrap();
        assert_eq!(record["state"], "complete");
        assert_eq!(record["before"]["task"], task);
        assert_eq!(record["before"]["plan"]["kind"], kind);
        let facts = &record["known"]["facts"];
        assert_eq!(facts["wholeMatchConfirmed"], kind == "Challenge");
        assert_eq!(facts["delivery"]["grossDebits"], json!({}));
        assert_eq!(facts["delivery"]["grossCredits"], credits);
        assert_eq!(facts["grantsReplay"], false);
    }
}

async fn run_local_team(
    root: &Path,
    account: &str,
    mut world: TeamWorld,
    fault: TeamFault,
) -> (crate::free_rewards::ResultSummary, TeamTrace) {
    let (authority, actor, mut peer, started) =
        bind_arena_workspace(root, account, world.now).await;
    let (service, execution, http) = authority.arena315_into_service().await;
    let source = root.join("legacy");
    let task = world.task;
    let rid = world.rid;
    let _reset = crate::transport::arena_team_native::HookReset;
    if fault == TeamFault::Partial {
        crate::transport::arena_team_native::partial_next(task.fight_command());
    }
    let queued = async {
        let result = service
            .run_admitted_tasks(vec![task.key().into()], 7, rid, "ns_300".into(), execution)
            .await;
        service.disconnect().await;
        let mut result = result.unwrap();
        assert_eq!(result.results.len(), 1);
        result.results.remove(0)
    };
    let (summary, (), trace) = tokio::join!(
        Box::pin(queued),
        Box::pin(actor.run()),
        Box::pin(team_peer(&mut peer, &mut world, fault, started, &source))
    );
    assert_eq!(http.completed().0, 0);
    (summary, trace)
}

#[tokio::test]
async fn arena_team_local_workspace_runs_both_saved_team_modes_and_confirms_chests() {
    for (task, commands, done) in [
        (teams::Task::Team, &[27240, 27252, 27224][..], 3),
        (teams::Task::Many, &[29016, 29018, 29019, 29031][..], 2),
    ] {
        let root = create_arena_workspace(task.key(), json!({"times":1,"dry_run":false}));
        let settings = root.path().join("settings-v1.protected");
        let saved = fs::read(&settings).unwrap();
        let source = root.path().join("legacy");
        let (result, trace) =
            run_local_team(root.path(), LOCAL_ARENA_ACCOUNTS[0], TeamWorld::new(task), TeamFault::None).await;
        assert_eq!(result.kind, Kind::Completed, "{}", result.detail);
        assert_eq!(result.done, done);
        assert_eq!(trace.writes.iter().map(|(command, _)| *command).collect::<Vec<_>>(), commands);
        assert_eq!(team_states(&team_rows(&source.join("diamond_spending.sqlite3"))), vec!["complete"; 3]);
        assert!(!source.join("task_params.json").exists());
        assert_eq!(fs::read(settings).unwrap(), saved);
    }
}

#[tokio::test]
async fn arena_team_local_workspace_preview_does_not_match_or_create_journal() {
    for task in [teams::Task::Team, teams::Task::Many] {
        let root = create_arena_workspace(task.key(), json!({"times":1}));
        let (result, trace) =
            run_local_team(root.path(), LOCAL_ARENA_ACCOUNTS[0], TeamWorld::new(task), TeamFault::None).await;
        assert_eq!(result.kind, Kind::Queried, "{}", result.detail);
        assert!(trace.writes.is_empty() && trace.controls.is_empty());
        assert!(!root.path().join("legacy/diamond_spending.sqlite3").exists());
    }
}

#[tokio::test]
async fn arena_team_local_workspace_keeps_unknown_challenge_after_alias_and_day_change() {
    for task in [teams::Task::Team, teams::Task::Many] {
        let root = create_arena_workspace(task.key(), json!({"times":1,"dry_run":false}));
        let path = root.path().join("legacy/diamond_spending.sqlite3");
        let mut world = TeamWorld::new(task);
        world.signed = true;
        let (first, trace) =
            run_local_team(root.path(), LOCAL_ARENA_ACCOUNTS[0], world, TeamFault::Partial).await;
        assert_eq!(first.kind, Kind::Pending, "{}", first.detail);
        assert_eq!(trace.partial, vec![task.fight_command()]);
        let rows = team_rows(&path);
        let expected = if task == teams::Task::Team {
            vec!["wire_entered"]
        } else {
            vec!["complete", "wire_entered"]
        };
        assert_eq!(team_states(&rows), expected);
        let mut reopened = TeamWorld::new(task);
        reopened.signed = true;
        reopened.now = NOW + 86400;
        let (second, trace) =
            run_local_team(root.path(), LOCAL_ARENA_ACCOUNTS[1], reopened, TeamFault::None).await;
        assert_eq!(second.kind, Kind::Pending, "{}", second.detail);
        assert!(trace.writes.is_empty() && trace.controls.is_empty());
        assert_eq!(team_rows(&path), rows);
    }
}

#[tokio::test]
async fn arena_team_local_workspace_protects_saved_own_role_in_an_opposing_team() {
    for task in [teams::Task::Team, teams::Task::Many] {
        let root = create_arena_workspace(task.key(), json!({"times":1,"dry_run":false}));
        let accounts = AccountStore::new(root.path().join("accounts-v1.json"));
        let revision = accounts.snapshot().unwrap().revision;
        let mut own = NewAccount::temporary("other-ally".into(), "synthetic-password".into(), Channel::Gjx);
        own.binding = Some(Binding { rid: 9, server_id: "ns_301".into(), name: "Different saved name".into() });
        accounts.add(revision.as_deref(), own).unwrap();
        let mut world = TeamWorld::new(task);
        world.signed = true;
        let (_, trace) =
            run_local_team(root.path(), LOCAL_ARENA_ACCOUNTS[0], world, TeamFault::None).await;
        let expected: &[u16] = if task == teams::Task::Many { &[29016] } else { &[] };
        assert_eq!(trace.writes.iter().map(|(command, _)| *command).collect::<Vec<_>>(), expected);
        assert!(trace.controls.is_empty());
    }
}

#[tokio::test]
async fn arena_team_public_saved_three_team_registration_battle_and_exact_reward() {
    let run = team_run(
        TeamWorld::new(teams::Task::Team),
        TeamFault::None,
        None,
        false,
    )
    .await;
    let r = run.result.unwrap();
    assert_eq!(r.kind, Kind::Completed, "{}", r.detail);
    assert_eq!(r.done, 3);
    assert_eq!(
        run.trace.writes.iter().map(|(c, _)| *c).collect::<Vec<_>>(),
        vec![27240, 27252, 27224]
    );
    assert_eq!(
        run.trace.controls.iter().filter(|c| **c == 20001).count(),
        3
    );
    assert_eq!(
        team_states(&team_rows(&run.path)),
        vec!["complete", "complete", "complete"]
    );
}
#[tokio::test]
async fn arena_team_many_matching_empty_confirmation_best_of_three_and_exact_reward() {
    let run = team_run(
        TeamWorld::new(teams::Task::Many),
        TeamFault::None,
        None,
        false,
    )
    .await;
    let r = run.result.unwrap();
    assert_eq!(r.kind, Kind::Completed, "{}", r.detail);
    assert_eq!(r.done, 2);
    assert_eq!(
        run.trace.writes.iter().map(|(c, _)| *c).collect::<Vec<_>>(),
        vec![29016, 29018, 29019, 29031]
    );
    assert_eq!(
        run.trace.controls.iter().filter(|c| **c == 20001).count(),
        2
    );
    assert_eq!(
        team_states(&team_rows(&run.path)),
        vec!["complete", "complete", "complete"]
    );
}
#[tokio::test]
async fn arena_team_preview_closed_and_global_busy_never_match_or_mutate() {
    for task in [teams::Task::Team, teams::Task::Many] {
        for (dry, fault) in [
            (true, TeamFault::None),
            (false, TeamFault::Closed),
            (false, TeamFault::Busy),
        ] {
            let mut w = TeamWorld::new(task);
            w.signed = true;
            let run = team_run(w, fault, None, dry).await;
            assert!(run.trace.writes.is_empty());
            assert!(team_rows(&run.path).is_empty());
            if dry {
                assert_eq!(run.result.unwrap().kind, Kind::Queried);
                assert!(!run.trace.commands.contains(&29016));
            }
        }
    }
}
#[tokio::test]
async fn arena_team_unknown_partial_same_role_next_day_never_replays() {
    for task in [teams::Task::Team, teams::Task::Many] {
        for fault in [TeamFault::MissingAck, TeamFault::Partial] {
            let mut w = TeamWorld::new(task);
            w.signed = true;
            let run = team_run(w, fault, None, false).await;
            let rows = team_rows(&run.path);
            assert!(
                team_states(&rows).contains(&"wire_entered".into()),
                "{task:?}/{fault:?}"
            );
            if fault == TeamFault::Partial {
                assert_eq!(run.trace.partial, vec![task.fight_command()]);
            }
            for now in [NOW, NOW + 86400] {
                let mut w = TeamWorld::new(task);
                w.now = now;
                w.signed = true;
                let again = team_run(
                    w,
                    TeamFault::None,
                    Some((run.source.clone(), run.free.clone())),
                    false,
                )
                .await;
                assert!(again.trace.writes.is_empty());
                assert_eq!(team_rows(&run.path), rows);
            }
            crate::economic::assert_combination_pending_original(&run.path, 7, "ns_300", true);
            crate::economic::assert_combination_pending_original(&run.path, 9, "ns_300", false);
        }
    }
}
#[tokio::test]
async fn arena_team_settlement_count_resource_role_and_source_faults_remain_unknown() {
    for fault in [
        TeamFault::MissingResult,
        TeamFault::WrongCount,
        TeamFault::GoldDip,
        TeamFault::ForeignRole,
        TeamFault::Source,
    ] {
        let mut w = TeamWorld::new(teams::Task::Team);
        w.signed = true;
        let run = team_run(w, fault, None, false).await;
        assert_eq!(
            run.trace.writes.iter().filter(|(c, _)| *c == 27252).count(),
            1,
            "{fault:?}"
        );
        assert_eq!(team_states(&team_rows(&run.path)), vec!["ack"], "{fault:?}");
        let again = team_run(
            TeamWorld::new(teams::Task::Team),
            TeamFault::None,
            Some((run.source.clone(), run.free.clone())),
            false,
        )
        .await;
        assert!(again.trace.writes.is_empty());
    }
}
#[tokio::test]
async fn arena_team_chest_ack_without_independent_resources_does_not_complete() {
    for task in [teams::Task::Team, teams::Task::Many] {
        let mut w = TeamWorld::new(task);
        w.signed = true;
        w.done = 1;
        w.count = 0;
        let run = team_run(w, TeamFault::NoCredit, None, false).await;
        assert_eq!(run.trace.writes.len(), 1);
        assert_eq!(team_states(&team_rows(&run.path)), vec!["ack"]);
        assert_eq!(run.result.unwrap().kind, Kind::Pending);
    }
}
#[tokio::test]
async fn arena_team_only_enemy_protection_stops_current_match_without_rematch() {
    for task in [teams::Task::Team, teams::Task::Many] {
        let mut w = TeamWorld::new(task);
        w.signed = true;
        let run = team_run(w, TeamFault::Blocked, None, false).await;
        assert!(!run.trace.commands.contains(&task.fight_command()));
        assert!(!run.trace.commands.contains(&29017));
        assert_eq!(
            run.trace.writes.len(),
            usize::from(task == teams::Task::Many)
        );
    }
}
#[tokio::test]
async fn arena_team_current_battle_resume_never_creates_new_match_or_challenge() {
    for task in [teams::Task::Team, teams::Task::Many] {
        let run = team_run(TeamWorld::new(task), TeamFault::Resume, None, false).await;
        let r = run.result.unwrap();
        assert_eq!(r.kind, Kind::Completed, "{}", r.detail);
        assert!(run.trace.controls.contains(&20028));
        assert!(!run.trace.commands.contains(&task.fight_command()));
        assert!(!run.trace.commands.contains(&29016));
    }
    let bad = team_run(
        TeamWorld::new(teams::Task::Team),
        TeamFault::ForeignResume,
        None,
        false,
    )
    .await;
    assert!(bad.trace.writes.is_empty());
    assert!(!bad.trace.controls.contains(&20028));
}
#[test]
fn arena_team_original_default_zero_limit_and_preserved_raw_settings() {
    for task in [teams::Task::Team, teams::Task::Many] {
        assert!(teams::Options::parse(task, None).unwrap().dry);
        let raw = json!({"times":0,"dry_run":false,"buy":false,"opaque":{"zero":0,"false":false,"null":null}});
        assert_eq!(
            teams::Options::parse(task, Some(&raw)).unwrap().saved(),
            &raw
        );
        for v in [
            json!({"times":21}),
            json!({"buy":true}),
            json!({"dry_run":"false"}),
        ] {
            assert!(teams::Options::parse(task, Some(&v)).is_err());
        }
    }
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("legacy");
    fs::create_dir(&source).unwrap();
    let bytes=serde_json::to_vec(&json!({"arenateam":{"times":3,"dry_run":false,"unknown":{"null":null,"false":false,"zero":0}}})).unwrap();
    fs::write(source.join("task_params.json"), &bytes).unwrap();
    let store = Store::new(root.path().join("settings.protected"));
    let saved = store.import_folder(None, &source).unwrap();
    let mut expected = saved.params["arenateam"].clone();
    expected["dry_run"] = json!(true);
    let edited = store
        .save_task(
            saved.revision.as_deref(),
            "arenateam",
            json!({"dry_run":true}),
        )
        .unwrap();
    assert_eq!(edited.params["arenateam"], expected);
    assert_eq!(fs::read(source.join("task_params.json")).unwrap(), bytes);
}
