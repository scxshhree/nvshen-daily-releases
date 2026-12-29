//! Original public prepared Service, real Actor/TCP, Store and same SQLite.
use super::*;
use crate::home_progression as domain;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HomeFault {
    None,
    MissingAck,
    AckOnly,
    NoResource,
    WrongAck,
    Refund,
    ForeignRole,
    Day,
    Source,
    DuplicateAck,
    Partial,
    Cancel,
}
struct HomeWorld {
    task: &'static str,
    rid: u32,
    now: u32,
    wallet: Value,
    bags: std::collections::BTreeMap<u16, Vec<Value>>,
    pages: std::collections::BTreeMap<u16, Value>,
    writes: u32,
}
impl HomeWorld {
    fn new(task: &'static str) -> Self {
        let mut out = Self {
            task,
            rid: 7,
            now: NOW,
            wallet: native(
                10302,
                json!({"lev":80,"gold":10000,"red_gold":100,"coin":10000000,"home_coin":100,"energy":100,"energy_max":50000}),
            ),
            bags: std::collections::BTreeMap::from([
                (10500, vec![]),
                (10501, vec![]),
                (10502, vec![]),
                (10503, vec![]),
            ]),
            pages: Default::default(),
            writes: 0,
        };
        match task {
            "homeworld" => {
                for (c, v) in [
                    (
                        26004,
                        json!({"use_id":1,"max_soft":200,"list":[{"id":1}],"is_finish":1}),
                    ),
                    (
                        26013,
                        json!({"list":[{"set_id":1,"reward":[],"collect":[{"bid":1},{"bid":2},{"bid":3}]}]}),
                    ),
                    (26019, json!({"list":[]})),
                    (26020, json!({"my_rank":1,"my_score":200,"rank_list":[]})),
                    (26001, json!({"floor":0,"soft":200,"acc_hook_time":3600})),
                    (
                        26009,
                        json!({"list":[{"rid":19,"srv_id":"ns_300","name":"Friend"}]}),
                    ),
                ] {
                    out.pages.insert(c, native(c, v));
                }
            }
            "halidom" => {
                out.pages.insert(22200,native(22200,json!({"list":[{"id":1,"lev":1,"exp":0,"step":0,"all_attr":[{"name":1,"val":10}]},{"id":2,"lev":1,"exp":0,"step":0,"all_attr":[{"name":1,"val":20}]}]})));
                for (id, bid) in [(1, 17001), (2, 17002)] {
                    out.bags
                        .get_mut(&10500)
                        .unwrap()
                        .push(item(10500, id, bid, 1000));
                }
            }
            "yanfu" => {
                out.pages.insert(29604,native(29604,json!({"list":[{"id":1001,"lev":1,"star":1,"is_control":0,"attrs":[{"attr_id":1,"attr_val":10}]},{"id":1002,"lev":1,"star":1,"is_control":0,"attrs":[{"attr_id":1,"attr_val":20}]}]})));
                out.pages.insert(
                    29607,
                    native(
                        29607,
                        json!({"power":100,"attrs":[{"attr_id":1,"attr_val":30}]}),
                    ),
                );
                out.pages.insert(29620,native(29620,json!({"end_time":3600,"activity":180,"junior_status":1,"senior_status":0,"reward_list":[]})));
                out.bags
                    .get_mut(&10500)
                    .unwrap()
                    .push(item(10500, 3, 72005, 1000));
            }
            _ => panic!("unknown home task"),
        }
        out
    }
    fn change_resource(&mut self, bid: u32, debit: u64, credit: u64) {
        if let Some(label) = crate::pyramid::Rules::asset_labels().unwrap().get(&bid) {
            let old = self.wallet[label].as_u64().unwrap();
            self.wallet[label] = json!(old.checked_sub(debit).unwrap() + credit);
        } else {
            let rows = self.bags.get_mut(&10500).unwrap();
            if let Some(row) = rows.iter_mut().find(|r| r["base_id"] == bid) {
                row["quantity"] = json!(
                    row["quantity"]
                        .as_u64()
                        .unwrap()
                        .checked_sub(debit)
                        .unwrap()
                        + credit
                );
            } else {
                assert_eq!(debit, 0);
                rows.push(item(10500, 100 + rows.len() as u32, bid, credit as u32));
            }
        }
    }
    fn mutate(&mut self, command: u16, values: &Value, fault: HomeFault) -> Value {
        self.writes += 1;
        let mut debits = std::collections::BTreeMap::new();
        let mut awards = std::collections::BTreeMap::new();
        let mut reply = if matches!(command, 29601 | 29622) {
            json!({"flag":1})
        } else {
            json!({"code":1})
        };
        if fault == HomeFault::AckOnly {
            return native(
                command,
                match command {
                    22203 | 26014 | 29601 => {
                        reply["id"] = values["id"].clone();
                        reply
                    }
                    _ => reply,
                },
            );
        }
        match command {
            26014 => {
                let id = values["id"].as_u64().unwrap() as u32;
                let rule = &domain::rules().unwrap()["home_suits"][id.to_string()];
                awards = domain::costs(&rule["rewards"]).unwrap();
                self.pages.get_mut(&26013).unwrap()["list"][0]["reward"]
                    .as_array_mut()
                    .unwrap()
                    .push(json!({"id":id}));
                reply["id"] = json!(id);
            }
            26016 => {
                self.pages.get_mut(&26001).unwrap()["acc_hook_time"] = json!(0);
                let bid = *crate::pyramid::Rules::asset_labels()
                    .unwrap()
                    .iter()
                    .find(|(_, label)| label.as_str() == "home_coin")
                    .unwrap()
                    .0;
                awards.insert(bid, 16);
            }
            26003 => {
                reply["rid"] = values["rid"].clone();
                reply["srv_id"] = values["srv_id"].clone();
                reply["floor"] = values["floor"].clone();
                // A new original random-target read may return another role;
                // the current Python invocation still visits exactly once.
                self.pages.get_mut(&26009).unwrap()["list"][0]["rid"]=json!(29);
            }
            22203 => {
                let id = values["id"].as_u64().unwrap() as u32;
                let row = self.pages.get_mut(&22200).unwrap()["list"]
                    .as_array_mut()
                    .unwrap()
                    .iter_mut()
                    .find(|r| r["id"] == id)
                    .unwrap();
                let level = row["lev"].as_u64().unwrap() as u32;
                let rule = &domain::rules().unwrap()["badges"][id.to_string()]["levels"]
                    [level.to_string()];
                debits = domain::costs(&rule["cost"]).unwrap();
                let exp = row["exp"].as_u64().unwrap() + rule["gain"].as_u64().unwrap();
                let total = rule["total"].as_u64().unwrap();
                row["lev"] = json!(u64::from(level) + exp / total);
                row["exp"] = json!(exp % total);
                row["all_attr"][0]["val"] = json!(row["all_attr"][0]["val"].as_u64().unwrap() + 1);
                reply["id"] = json!(id);
            }
            29601 => {
                let id = values["id"].as_u64().unwrap() as u32;
                let row = self.pages.get_mut(&29604).unwrap()["list"]
                    .as_array_mut()
                    .unwrap()
                    .iter_mut()
                    .find(|r| r["id"] == id)
                    .unwrap();
                let level = row["lev"].as_u64().unwrap() as u32 + 1;
                let kind = domain::rules().unwrap()["yanfu"]["items"][id.to_string()]["type"]
                    .as_u64()
                    .unwrap();
                debits = domain::costs(
                    &domain::rules().unwrap()["yanfu"]["levels"][format!("{kind}_{level}")]
                        ["expend"],
                )
                .unwrap();
                row["lev"] = json!(level);
                row["attrs"][0]["attr_val"] =
                    json!(row["attrs"][0]["attr_val"].as_u64().unwrap() + 1);
                let summary = self.pages.get_mut(&29607).unwrap();
                summary["power"] = json!(summary["power"].as_u64().unwrap() + 1);
                summary["attrs"][0]["attr_val"] =
                    json!(summary["attrs"][0]["attr_val"].as_u64().unwrap() + 1);
                reply["id"] = json!(id);
            }
            29622 => {
                let state = crate::battlepass::State::parse(
                    29620,
                    self.pages[&29620].clone(),
                    domain::pass_rules().unwrap(),
                )
                .unwrap();
                let options = crate::battlepass::Options::parse(Some(
                    &json!({"claim":true,"meme_only":true,"dry_run":false,"max_claim":1}),
                ))
                .unwrap();
                let plan = crate::battlepass::plan_claim(
                    &state,
                    domain::pass_rules().unwrap(),
                    &options,
                    1,
                    u64::from(self.now),
                )
                .unwrap()
                .unwrap();
                awards = plan.items;
                let row = self.pages.get_mut(&29620).unwrap()["reward_list"]
                    .as_array_mut()
                    .unwrap();
                row.push(json!({"reward_id":values["reward_id"],"status1":1,"status2":0}));
            }
            _ => panic!("unknown home mutation {command}"),
        }
        if fault != HomeFault::NoResource {
            for (bid, n) in debits {
                self.change_resource(bid, n, 0);
            }
            for (bid, n) in awards {
                self.change_resource(bid, 0, n);
            }
        }
        if fault == HomeFault::WrongAck {
            reply[if command == 29622 {
                "flag"
            } else if command == 26003 {
                "rid"
            } else {
                "id"
            }] = json!(if command == 29622 { 0 } else { 199 });
        }
        native(command, reply)
    }
}
struct HomeTrace {
    commands: Vec<u16>,
    writes: Vec<(u16, Value)>,
    partial: Vec<u16>,
}
async fn home_peer(
    peer: &mut TcpStream,
    world: &mut HomeWorld,
    fault: HomeFault,
    started: Instant,
    source: &Path,
) -> HomeTrace {
    home_peer_until(peer, world, fault, started, source, false).await
}

async fn home_peer_until(
    peer: &mut TcpStream,
    world: &mut HomeWorld,
    fault: HomeFault,
    started: Instant,
    source: &Path,
    handoff: bool,
) -> HomeTrace {
    let mut trace = HomeTrace {
        commands: vec![],
        writes: vec![],
        partial: vec![],
    };
    while let Some(request) = next(peer).await {
        let command=request.command;
        if !request.complete {assert!(domain::MUTATIONS.contains(&command));trace.partial.push(command);break;}
        let values=decoded(&request);
        trace.commands.push(command);
        let mut bytes = if domain::MUTATIONS.contains(&command) {
            trace.writes.push((command, values.clone()));
            if fault == HomeFault::MissingAck {
                continue;
            }
            let reply = world.mutate(command, &values, fault);
            let mut bytes = frame(command, reply);
            if fault == HomeFault::Source {
                equal_replace(&source.join("task_params.json"));
            }
            if fault == HomeFault::DuplicateAck {
                bytes.extend(bytes.clone());
            }
            if fault == HomeFault::Refund {
                let old = world.wallet["gold"].as_u64().unwrap();
                bytes.extend(frame(10302, world.wallet.clone()));
                bytes.extend(frame(10305, json!({"assets":[{"label":3,"val":old-1}]})));
                bytes.extend(frame(10305, json!({"assets":[{"label":3,"val":old}]})));
            }
            bytes
        } else {
            match command {
                1199 => frame(
                    command,
                    json!({"time":world.now+started.elapsed().as_secs()as u32+if world.writes>0&&fault==HomeFault::Day{86400}else{0}}),
                ),
                10300 => {
                    let mut bytes = frame(
                        10301,
                        json!({
                            "rid":if world.writes>0&&fault==HomeFault::ForeignRole{99}else{world.rid},
                            "srv_id":"ns_300","name":"Fixture","lev":world.wallet["lev"],
                            "gid":u8::from(handoff),"gsrv_id":if handoff {"ns_300"} else {""},
                        }),
                    );
                    bytes.extend(frame(10302, world.wallet.clone()));
                    bytes
                }
                10500..=10503 => frame(
                    command,
                    json!({"volume":1000,"open_times":0,"item_list":world.bags[&command]}),
                ),
                c if domain::PAGES.contains(&c) => frame(c, world.pages[&c].clone()),
                _ => panic!("unknown original home read {command} after {:?}", trace.commands),
            }
        };
        if peer.write_all(&bytes).await.is_err() {
            break;
        }
        if handoff && world.writes == 1 && trace.commands.ends_with(&[10300,1199])
            && trace.commands.iter().rev().take_while(|command| **command != 29601)
                .filter(|command| **command == 29604).count() == 2
        {
            break;
        }
        bytes.clear();
    }
    trace
}
struct HomeRun {
    _seed: Option<tempfile::TempDir>,
    root: tempfile::TempDir,
    source: PathBuf,
    free: PathBuf,
    result: Result<crate::tasks::Batch, String>,
    trace: HomeTrace,
}
#[inline(never)]
fn home_run(
    mut world: HomeWorld,
    options: Value,
    fault: HomeFault,
    shared: Option<(PathBuf, PathBuf)>,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = HomeRun>>> {
    Box::pin(async move {
        let task = world.task;
        let seed = if shared.is_none() {
            Some(tempfile::tempdir().unwrap())
        } else {
            None
        };
        let params = json!({"arena":options235(0),(task):options});
        let alias = if shared.is_some() {
            "home-alias"
        } else {
            "recruit71"
        };
        let shared = shared.or_else(|| {
            let seed = seed.as_ref().unwrap();
            let source = seed.path().join("legacy");
            fs::create_dir(&source).unwrap();
            fs::write(
                source.join("task_params.json"),
                serde_json::to_vec(&params).unwrap(),
            )
            .unwrap();
            fs::write(source.join("unattended.lock"), b"").unwrap();
            Some((source, seed.path().join("free-rewards-v1.sqlite3")))
        });
        let f = fixture_as(params, world.rid, world.now, shared, alias).await;
        let original = fs::read(f.source.join("task_params.json")).unwrap();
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
        http.repeat_first_pending_for_fixture(1);
        let free = execution.reward_admission().journal_path.clone();
        let mut peer = peer.unwrap();
        let _reset = crate::transport::home_progression_native::HomeProgressionHookReset;
        if fault == HomeFault::Partial {
            crate::transport::home_progression_native::partial_next();
        }
        if fault == HomeFault::Cancel {
            crate::transport::home_progression_native::set_test_hook(
                "before-socket-enter",
                Box::new(|cancel| cancel.cancel()),
            );
        }
        let rid = world.rid;
        let caller = async {
            assert!(service
                .run_tasks(
                    vec![task.into()],
                    7,
                    rid,
                    "ns_300".into(),
                    execution.reward_admission().clone()
                )
                .await
                .is_err());
            let result = service
                .run_prepared_tasks(vec![task.into()], 7, rid, "ns_300".into(), execution)
                .await;
            service.disconnect().await;
            result
        };
        let (result, (), trace) = tokio::join!(
            Box::pin(caller),
            actor.unwrap().run(),
            Box::pin(home_peer(
                &mut peer,
                &mut world,
                fault,
                native_started,
                &source
            ))
        );
        assert_eq!(http.completed().0, 0);
        if fault != HomeFault::Source {
            assert_eq!(fs::read(source.join("task_params.json")).unwrap(), original);
        }
        HomeRun {
            _seed: seed,
            root,
            source,
            free,
            result,
            trace,
        }
    })
}
fn home_rows(run: &HomeRun) -> Vec<Value> {
    home_rows_at(&run.source.join("diamond_spending.sqlite3"))
}
fn home_rows_at(path: &Path) -> Vec<Value> {
    if !path.exists() {
        return vec![];
    }
    let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let exists: bool = db
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='home_progression_attempts_v1')",
            [],
            |r| r.get(0),
        )
        .unwrap();
    if !exists {
        return vec![];
    }
    let mut q = db
        .prepare("SELECT record_json FROM home_progression_attempts_v1 ORDER BY rowid")
        .unwrap();
    let rows = q
        .query_map([], |r| r.get::<_, String>(0))
        .unwrap()
        .map(|s| serde_json::from_str(&s.unwrap()).unwrap())
        .collect();
    rows
}
fn active_options(task: &str) -> Value {
    match task {
        "homeworld" => json!({"claim":true,"claim_coin":true,"visit":true,"dry_run":false}),
        "halidom" => {
            json!({"do":true,"times":2,"per_id":2,"unlock":false,"advance":false,"dry_run":false})
        }
        _ => json!({"claim":true,"max_claim":1,"upgrade":true,"max_upgrades":3,"dry_run":false}),
    }
}

pub(in crate::transport) async fn lobby_yanfu_peer(
    peer: &mut TcpStream, started: Instant, source: &Path, rid: u32, now: u32,
    wallet: Value, bag: Vec<Value>,
) -> (Value, Vec<Value>) {
    let mut world = HomeWorld::new("yanfu");
    world.rid = rid;
    world.now = now;
    world.wallet.as_object_mut().unwrap().extend(wallet.as_object().unwrap().clone());
    world.pages.get_mut(&29620).unwrap().as_object_mut().unwrap().extend(json!({
        "activity":80,"reward_list":[{"reward_id":1,"status1":1,"status2":0}],
    }).as_object().unwrap().clone());
    world.bags.insert(10500,bag);
    let before_coin = world.wallet["coin"].as_u64().unwrap();
    let materials = |bag: &[Value]| bag.iter().find(|row| row["base_id"] == 72005)
        .unwrap()["quantity"].as_u64().unwrap();
    let before_materials = materials(&world.bags[&10500]);
    let trace = home_peer_until(peer,&mut world,HomeFault::None,started,source,true).await;
    assert_eq!(trace.writes.iter().map(|(command, _)| *command).collect::<Vec<_>>(), [29601]);
    assert_eq!(world.pages[&29604]["list"][0]["lev"], 2);
    assert_eq!(world.wallet["coin"], before_coin - 22_000);
    assert_eq!(materials(&world.bags[&10500]), before_materials - 20);
    (world.wallet, world.bags.remove(&10500).unwrap())
}

pub(in crate::transport) fn assert_lobby_yanfu_receipt(path: &Path) {
    let rows = home_rows_at(path);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["state"], "complete");
}

#[inline(never)]
fn run_home_workspace<'a>(
    root: &'a Path,
    account: &'a str,
    mut world: HomeWorld,
    fault: HomeFault,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = (crate::free_rewards::ResultSummary, HomeTrace)> + 'a>> {
    Box::pin(async move {
        let task = world.task;
        let (authority, actor, mut peer, started) = bind_arena_workspace(root, account, world.now).await;
        let (service, execution, http) = authority.arena315_into_service().await;
        http.repeat_first_pending_for_fixture(1);
        let source = root.join("legacy");
        let caller = async {
            let result = service
                .run_prepared_tasks(vec![task.into()], 7, 7, "ns_300".into(), execution)
                .await;
            service.disconnect().await;
            let mut batch = result.unwrap();
            assert_eq!(batch.results.len(), 1);
            batch.results.remove(0)
        };
        let (result, (), trace) = tokio::join!(
            Box::pin(caller),
            Box::pin(actor.run()),
            Box::pin(home_peer(&mut peer, &mut world, fault, started, &source))
        );
        assert_eq!(http.completed().0, 0);
        assert!(!source.join("task_params.json").exists());
        (result, trace)
    })
}

#[tokio::test]
async fn home_progression_local_workspace_applies_only_the_saved_claims_and_item_budgets() {
    for (task, expected, done) in [
        ("homeworld", &[26014, 26016, 26003][..], 2),
        ("halidom", &[22203, 22203][..], 2),
        ("yanfu", &[29622, 29601, 29601][..], 3),
    ] {
        let root = create_arena_workspace(task, active_options(task));
        let settings = root.path().join("settings-v1.protected");
        let accounts = root.path().join("accounts-v1.json");
        let saved_settings = fs::read(&settings).unwrap();
        let saved_accounts = fs::read(&accounts).unwrap();
        let (result, trace) = run_home_workspace(
            root.path(), LOCAL_ARENA_ACCOUNTS[0], HomeWorld::new(task), HomeFault::None,
        ).await;
        assert_eq!((result.kind, result.done), (Kind::Completed, done), "{task}: {}", result.detail);
        assert_eq!(trace.writes.iter().map(|(command, _)| *command).collect::<Vec<_>>(), expected);
        let rows = home_rows_at(&root.path().join("legacy/diamond_spending.sqlite3"));
        assert!(!rows.is_empty());
        assert!(rows.iter().all(|row| row["state"] == "complete"));
        assert_eq!(fs::read(settings).unwrap(), saved_settings);
        assert_eq!(fs::read(accounts).unwrap(), saved_accounts);
    }
}

#[tokio::test]
async fn home_progression_local_workspace_reopens_unknown_yanfu_without_repeating_after_transfer() {
    let root = create_arena_workspace(
        "yanfu", json!({"claim":true,"max_claim":1,"upgrade":false,"dry_run":false}),
    );
    let journal = root.path().join("legacy/diamond_spending.sqlite3");
    let (result, trace) = run_home_workspace(
        root.path(), LOCAL_ARENA_ACCOUNTS[0], HomeWorld::new("yanfu"), HomeFault::None,
    ).await;
    assert_eq!((result.kind, result.done), (Kind::Completed, 1), "{}", result.detail);
    assert_eq!(trace.writes.iter().map(|(command, _)| *command).collect::<Vec<_>>(), [29622]);

    let mut world = HomeWorld::new("yanfu");
    world.now += 86400;
    let (result, trace) = run_home_workspace(
        root.path(), LOCAL_ARENA_ACCOUNTS[0], world, HomeFault::MissingAck,
    ).await;
    assert_eq!(result.kind, Kind::Pending, "{}", result.detail);
    assert_eq!(trace.writes.iter().map(|(command, _)| *command).collect::<Vec<_>>(), [29622]);
    let original = home_rows_at(&journal);
    assert_eq!(original.len(), 2);
    assert_eq!(original[0]["state"], "complete");
    assert_eq!(original[1]["state"], "wire_entered");

    let bytes = fs::read(&journal).unwrap();
    let mut sealed = Vec::new();
    let password = "synthetic-home-progression-transfer";
    crate::migration::export(root.path(), password, |package| {
        sealed.extend_from_slice(package);
        Ok(())
    }).unwrap();
    let device = tempfile::tempdir().unwrap();
    assert!(crate::migration::import(device.path(), &sealed, password).unwrap().generation_changed);
    let generation = crate::migration::generation::folder(device.path()).unwrap();
    let restored = generation.join("legacy/diamond_spending.sqlite3");
    let mut later = HomeWorld::new("yanfu");
    later.now += 2 * 86400;
    let (result, trace) = run_home_workspace(
        &generation, LOCAL_ARENA_ACCOUNTS[1], later, HomeFault::None,
    ).await;
    assert_eq!(result.kind, Kind::Pending, "{}", result.detail);
    assert!(trace.writes.is_empty());
    assert_eq!(home_rows_at(&restored), original);
    assert_eq!(fs::read(restored).unwrap(), bytes);
    assert_eq!(fs::read(journal).unwrap(), bytes);
}

#[tokio::test]
async fn home_progression_closed_home_keeps_suit_entitlement_without_room_visit_or_auto_figure() {
    let mut world = HomeWorld::new("homeworld");
    world.pages.get_mut(&26004).unwrap()["is_finish"] = json!(0);
    let run = home_run(world, active_options("homeworld"), HomeFault::None, None).await;
    assert_eq!(run.result.as_ref().unwrap().results[0].done, 1);
    assert_eq!(
        run.trace.writes.iter().map(|(c, _)| *c).collect::<Vec<_>>(),
        vec![26014]
    );
    assert!(!run
        .trace
        .commands
        .iter()
        .any(|command| [26001, 26003, 26005, 26006, 26007, 26009, 26016].contains(command)));
}
#[tokio::test]
async fn home_progression_stale_native_clock_at_original_final_socket_has_zero_mutation_bytes() {
    crate::transport::home_progression_native::set_test_hook(
        "before-socket-enter",
        Box::new(|_| std::thread::sleep(Duration::from_secs(9))),
    );
    let run = home_run(
        HomeWorld::new("halidom"),
        active_options("halidom"),
        HomeFault::None,
        None,
    )
    .await;
    assert_eq!(run.result.as_ref().unwrap().results[0].done, 0);
    assert!(run.trace.writes.is_empty());
    assert_ne!(home_rows(&run)[0]["state"], "complete");
}
#[tokio::test]
async fn home_progression_homeworld_original_prepared_suit_coin_and_readonly_visit_confirm_independent_loot(
) {
    let run = home_run(
        HomeWorld::new("homeworld"),
        active_options("homeworld"),
        HomeFault::None,
        None,
    )
    .await;
    let result = &run.result.as_ref().unwrap().results[0];
    assert_eq!(result.kind, Kind::Completed, "{}", result.detail);
    assert_eq!(result.done, 2);
    assert_eq!(
        run.trace.writes.iter().map(|(c, _)| *c).collect::<Vec<_>>(),
        vec![26014, 26016, 26003]
    );
    assert!(home_rows(&run).iter().all(|r| r["state"] == "complete"));
}
#[tokio::test]
async fn home_progression_halidom_original_prepared_total_and_per_badge_caps_preserve_exact_energy_and_coin(
) {
    let run = home_run(
        HomeWorld::new("halidom"),
        active_options("halidom"),
        HomeFault::None,
        None,
    )
    .await;
    let result = &run.result.as_ref().unwrap().results[0];
    assert_eq!(result.done, 2, "{}", result.detail);
    assert!(run
        .trace
        .writes
        .iter()
        .all(|(c, v)| *c == 22203 && v["id"] == 1));
    let rows = home_rows(&run);
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().all(|r| r["state"] == "complete"));
}
#[tokio::test]
async fn home_progression_yanfu_original_prepared_claim_then_each_distinct_treasure_once() {
    let run = home_run(
        HomeWorld::new("yanfu"),
        active_options("yanfu"),
        HomeFault::None,
        None,
    )
    .await;
    let result = &run.result.as_ref().unwrap().results[0];
    assert_eq!(result.done, 3, "{}", result.detail);
    assert_eq!(
        run.trace.writes.iter().map(|(c, _)| *c).collect::<Vec<_>>(),
        vec![29622, 29601, 29601]
    );
    assert_eq!(run.trace.writes[1].1["id"], 1001);
    assert_eq!(run.trace.writes[2].1["id"], 1002);
    assert!(home_rows(&run).iter().all(|r| r["state"] == "complete"));
}
#[tokio::test]
async fn home_progression_each_original_dry_and_disabled_option_has_no_native_mutation_or_attempt()
{
    for task in ["homeworld", "halidom", "yanfu"] {
        for dry in [false, true] {
            let options = if dry {
                let mut row = active_options(task);
                row["dry_run"] = json!(true);
                row
            } else {
                json!({"claim":false,"claim_coin":false,"visit":false,"do":false,"times":0,"per_id":0,"upgrade":false,"max_claim":0,"max_upgrades":0,"dry_run":false})
            };
            let run = home_run(HomeWorld::new(task), options, HomeFault::None, None).await;
            assert_eq!(run.result.as_ref().unwrap().results[0].done, 0);
            assert!(run.trace.writes.is_empty());
            assert!(home_rows(&run).is_empty());
        }
    }
}
#[tokio::test]
async fn home_progression_badge_unlock_and_advance_never_auto_select_or_send_any_infusion() {
    for key in ["unlock", "advance"] {
        let mut options = active_options("halidom");
        options[key] = json!(true);
        let run = home_run(HomeWorld::new("halidom"), options, HomeFault::None, None).await;
        assert!(run.trace.writes.is_empty());
        assert!(home_rows(&run).is_empty());
        assert_eq!(run.result.as_ref().unwrap().results[0].kind, Kind::Failed);
    }
}
#[tokio::test]
async fn home_progression_insufficient_native_coin_and_materials_never_send_upgrades() {
    for task in ["halidom", "yanfu"] {
        let mut world = HomeWorld::new(task);
        world.wallet["coin"] = json!(0);
        for rows in world.bags.values_mut() {
            for row in rows {
                row["quantity"] = json!(0);
            }
        }
        let mut options = active_options(task);
        options["claim"] = json!(false);
        let run = home_run(world, options, HomeFault::None, None).await;
        assert!(run.trace.writes.is_empty());
        assert!(home_rows(&run).is_empty());
    }
}
#[tokio::test]
async fn home_progression_ack_only_no_resources_wrong_id_duplicate_and_refund_preserve_one_unknown()
{
    for task in ["homeworld", "halidom", "yanfu"] {
        for fault in [
            HomeFault::MissingAck,
            HomeFault::AckOnly,
            HomeFault::NoResource,
            HomeFault::WrongAck,
            HomeFault::DuplicateAck,
            HomeFault::Refund,
        ] {
            let run = home_run(HomeWorld::new(task), active_options(task), fault, None).await;
            assert_eq!(
                run.result.as_ref().unwrap().results[0].done,
                0,
                "{task} {fault:?}"
            );
            assert_eq!(run.trace.writes.len(), 1, "{task} {fault:?}");
            assert_ne!(home_rows(&run)[0]["state"], "complete");
        }
    }
}
#[tokio::test]
async fn home_progression_foreign_role_day_or_source_after_actual_write_cannot_settle_or_continue()
{
    for task in ["homeworld", "halidom", "yanfu"] {
        for fault in [HomeFault::ForeignRole, HomeFault::Day, HomeFault::Source] {
            let run = home_run(HomeWorld::new(task), active_options(task), fault, None).await;
            assert_eq!(run.result.as_ref().unwrap().results[0].done, 0);
            assert_eq!(run.trace.writes.len(), 1);
            assert_ne!(home_rows(&run)[0]["state"], "complete");
        }
    }
}
#[tokio::test]
async fn home_progression_partial_and_cancel_at_original_socket_never_authorize_a_second_attempt() {
    for fault in [HomeFault::Partial, HomeFault::Cancel] {
        let run = home_run(
            HomeWorld::new("halidom"),
            active_options("halidom"),
            fault,
            None,
        )
        .await;
        assert_eq!(run.result.as_ref().unwrap().results[0].done, 0);
        assert!(run.trace.writes.is_empty());
        assert_eq!(run.trace.partial,if fault==HomeFault::Partial{vec![22203]}else{vec![]});
        assert_eq!(home_rows(&run).len(), 1);
        assert_ne!(home_rows(&run)[0]["state"], "complete");
    }
}
#[tokio::test]
async fn home_progression_unknown_restart_saved_alias_new_day_retains_exact_original_attempt_and_other_role_runs(
) {
    let run = home_run(
        HomeWorld::new("halidom"),
        active_options("halidom"),
        HomeFault::MissingAck,
        None,
    )
    .await;
    let before = home_rows(&run);
    let bytes = fs::read(run.source.join("diamond_spending.sqlite3")).unwrap();
    for day in [0, 86400] {
        let mut world = HomeWorld::new("halidom");
        world.now = NOW + day;
        let retry = home_run(
            world,
            active_options("halidom"),
            HomeFault::None,
            Some((run.source.clone(), run.free.clone())),
        )
        .await;
        assert!(retry.trace.writes.is_empty());
        assert_eq!(home_rows(&retry), before);
    }
    assert_eq!(
        fs::read(run.source.join("diamond_spending.sqlite3")).unwrap(),
        bytes
    );
    let mut world = HomeWorld::new("halidom");
    world.rid = 9;
    let other = home_run(
        world,
        active_options("halidom"),
        HomeFault::None,
        Some((run.source.clone(), run.free.clone())),
    )
    .await;
    assert_eq!(other.result.as_ref().unwrap().results[0].done, 2);
}

#[tokio::test]
async fn home_progression_actual_selected_account_batch_worker_uses_prepared_entry_and_original_native_result(
) {
    for fault in [HomeFault::None, HomeFault::MissingAck] {
        let seed = tempfile::tempdir().unwrap();
        let source = seed.path().join("legacy");
        fs::create_dir(&source).unwrap();
        let options =
            json!({"do":true,"times":1,"per_id":1,"unlock":false,"advance":false,"dry_run":false});
        let params = json!({"arena":options235(0),"halidom":options});
        fs::write(
            source.join("task_params.json"),
            serde_json::to_vec(&params).unwrap(),
        )
        .unwrap();
        fs::write(source.join("unattended.lock"), b"").unwrap();
        let free = seed.path().join("free-rewards-v1.sqlite3");
        let f = fixture_as(params, 7, NOW, Some((source, free)), "recruit71").await;
        let Fixture {
            root: _root,
            source,
            accounts,
            settings: _,
            authority,
            actor,
            peer,
            native_started,
        } = f;
        let store = crate::accounts::Store::new(accounts);
        let all = store.snapshot().unwrap();
        let selection = store
            .select_batch(all.revision.as_deref(), &[all.accounts[0].id.clone()])
            .unwrap();
        let (service, admission, http) = authority.arena315_into_service().await;
        http.repeat_first_pending_for_fixture(1);
        let controller = crate::batch::Controller::connected_recruit180_fixture(service);
        let id = controller
            .start(crate::batch::Request {
                accounts: selection,
                mode: crate::batch::Mode::Tasks,
                concurrency: 1,
                keys: vec!["halidom".into()],
                admission,
            })
            .unwrap();
        let mut peer = peer.unwrap();
        let mut world = HomeWorld::new("halidom");
        let monitor = async {
            tokio::time::timeout(Duration::from_secs(120), async {
                loop {
                    if !controller.snapshot().await.active {
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
            })
            .await
            .unwrap();
            controller.disconnect_all(&id).await.unwrap();
        };
        let ((), (), trace) = tokio::join!(
            Box::pin(monitor),
            actor.unwrap().run(),
            Box::pin(home_peer(
                &mut peer,
                &mut world,
                fault,
                native_started,
                &source
            ))
        );
        let state = controller.snapshot().await;
        assert_eq!(state.rows.len(), 1);
        let row = &state.rows[0];
        assert_eq!(row.role.rid, 7);
        assert_eq!(row.results[0].task, "halidom");
        assert_eq!(row.results[0].done, usize::from(fault == HomeFault::None));
        assert_eq!(
            row.status,
            if fault == HomeFault::None {
                crate::batch::Status::Completed
            } else {
                crate::batch::Status::Pending
            }
        );
        assert_eq!(trace.writes.len(), 1);
        assert_eq!(http.completed().0, 0);
    }
}
