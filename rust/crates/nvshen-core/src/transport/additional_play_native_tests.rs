//! Public saved execution, one real TCP Actor and canonical SQLite evidence.
use super::*;
use crate::additional_play as play;
use std::collections::BTreeMap;

#[test]
fn additional_play_valentine_retained_type41_probe_resumes_same_round() {
    fn packet(c: u16, v: Value, sequence: u64) -> Packet {
        let wire = frame(c, native(c, v));
        let body = wire[6..].to_vec();
        let decoded = Codec::bundled().unwrap().decode(c, &body).unwrap();
        assert!(decoded.tail.is_empty());
        Packet {
            sequence,
            command: c,
            body: body.into(),
            data: Some(decoded.data),
            tail: Vec::new().into(),
        }
    }
    let codec = Codec::bundled().unwrap();
    let world = PlayWorld::new("valentine");
    let wire = world.init();
    let initial = codec.decode(20027, &wire[6..]).unwrap().data;
    let role = crate::login::gateway::Role {
        rid: 7,
        server_id: "ns_300".into(),
        name: "Fixture".into(),
        level: 80,
    };
    let mut battle = play::battle::Battle::challenge(
        &play::Plan::Challenge { target: 5 },
        &role,
        play::Task::Valentine,
        0,
        Instant::now(),
        90,
    )
    .unwrap();
    for p in [
        packet(20027, initial.clone(), 1),
        packet(20001, json!({"code":1}), 2),
        packet(20002, json!({"combat_type":41,"action_count":1}), 3),
        packet(20004, json!({"combat_type":41,"action_count":1}), 4),
    ] {
        battle.observe(codec, &p, Instant::now()).unwrap();
        battle.controls.clear();
    }
    let round = battle.begin_probe().unwrap();
    assert_eq!(round, 1);
    let mut resumed = initial;
    resumed["action_count"] = json!(1);
    battle
        .resume_probe(
            codec,
            &[
                packet(20060, json!({"combat_type":41,"type":1}), 5),
                packet(20013, resumed, 6),
            ],
            round,
            Instant::now(),
        )
        .unwrap();
    assert_eq!(battle.controls.front().unwrap().0, 20028);
    battle.controls.clear();
    battle
        .observe(codec, &packet(20028, json!({"code":1}), 7), Instant::now())
        .unwrap();
    battle
        .observe(
            codec,
            &packet(20002, json!({"combat_type":41,"action_count":2}), 8),
            Instant::now(),
        )
        .unwrap();
    assert!(battle.controls.iter().any(|(c, _, _)| *c == 20019));
    assert!(battle
        .observe(
            codec,
            &packet(20004, json!({"combat_type":42,"action_count":2}), 9),
            Instant::now()
        )
        .is_err());
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PlayFault {
    None,
    Prepared,
    Policy440,
    MissingAck,
    Reject,
    WrongState,
    NoCredit,
    GoldDip,
    ForeignRole,
    Day,
    Source,
    Partial,
    NoResult,
    WrongTarget,
    NoPush,
    Grouped,
    Absent,
    Exchange,
    Busy,
}
struct PlayWorld {
    task: &'static str,
    base: World,
    endless: BTreeMap<u32, Value>,
    rid: u32,
    used: bool,
}
impl PlayWorld {
    fn new(task: &'static str) -> Self {
        let mut out = Self {
            task,
            base: World::new("idle", 7, NOW),
            endless: BTreeMap::new(),
            rid: 7,
            used: false,
        };
        out.base.pages.clear();
        out.base.awards.clear();
        match task {
            "chains" => {
                out.page(25200,json!({"chapter_info":[{"id":1,"all_star":10,"award_info":[{"id":1,"flag":1}],"is_finish":0}]}));
                out.page(
                    24900,
                    json!({"lev":2,"period":1,"lev_reward":[{"lev":2,"flag":1}]}),
                );
                for c in [24952, 28616] {
                    out.page(c, json!({"period":1,"lev":1,"end_time":NOW+3600,"list":[]}));
                }
                out.page(24220,json!({"status":1,"result":1,"end_time":NOW+3600,"guild_war_box":[{"order":1,"rid":0,"sid":"","name":"","item_id":0,"item_num":0}]}));
                out.page(26500,json!({"sprite_hatchs":[{"id":1,"is_open":1,"state":2,"do_id":1,"all_end_time":0}],"info":[]}));
                for kind in [5, 1, 2, 3, 4] {
                    out.endless.insert(
                        kind,
                        native(
                            23903,
                            json!({"id":1,"status":1,"max_id":5,"type":kind,"rewarded":[]}),
                        ),
                    );
                }
                out.page(13300,json!({"present_count":1,"draw_count":1,"draw_all":20,"friend_list":[{"rid":40,"srv_id":"ns_301","name":"Friend","is_present":0,"is_draw":1}]}));
            }
            "valentine" => {
                let mut entry = event(93050, 150, 55, 71017);
                entry["remain_sec"] = json!(7200);
                out.base.events = vec![entry];
                out.page(28800, json!({"id":5,"time":2,"buy_time":2}));
            }
            "totem" => {
                let mut entry = event(993066, 1, 55, 7);
                entry["remain_sec"] = json!(172800);
                out.base.events = vec![entry];
                out.page(16603,json!({"bid":993066,"remain_sec":172800,"args":[{"args_key":1,"args_val":10,"args_str":""},{"args_key":2,"args_val":10,"args_str":""}]}));
                out.base
                    .bags
                    .insert(10500, vec![item(10500, 1, 500098, 20)]);
            }
            _ => panic!("unknown additional fixture"),
        }
        out
    }
    fn page(&mut self, c: u16, v: Value) {
        self.base.pages.insert(c, native(c, v));
    }
    fn award(&mut self, rewards: BTreeMap<u32, u64>) {
        self.base.awards = rewards;
        self.base.award();
    }
    fn init(&self) -> Vec<u8> {
        let codec = Codec::bundled().unwrap();
        let fields = &codec.schema.recv["20027"]
            .iter()
            .find(|f| f.name == "objects")
            .unwrap()
            .fields;
        let mut own = defaults(fields);
        own["owner_id"] = json!(self.rid);
        own["owner_srv_id"] = json!("ns_300");
        own["group"] = json!(1);
        own["object_id"] = json!(1);
        let mut target = defaults(fields);
        target["group"] = json!(2);
        target["object_id"] = json!(2);
        frame(
            20027,
            native(
                20027,
                json!({"combat_type":41,"actor_role_name":"Fixture","target_role_name":"Mask","objects":[own,target]}),
            ),
        )
    }
    fn finish(&mut self, fault: PlayFault) -> Vec<u8> {
        if fault != PlayFault::WrongState {
            self.base.pages.get_mut(&28800).unwrap()["time"] =
                json!(self.base.pages[&28800]["time"].as_u64().unwrap() - 1);
        }
        if fault != PlayFault::NoCredit {
            self.award(BTreeMap::from([(1, 100)]));
        }
        let mut bytes = frame(
            20006,
            native(
                20006,
                json!({"combat_type":41,"result":1,"target_role_name":"Mask"}),
            ),
        );
        if fault != PlayFault::NoResult {
            bytes.extend(frame(28802,native(28802,json!({"all_dps":999,"target_role_name":if fault==PlayFault::WrongTarget{"Foreign"}else{"Mask"},"reward":[{"base_id":1,"num":100}]}))));
        }
        if fault!=PlayFault::NoPush {bytes.extend(frame(10302, self.base.wallet.clone()));}
        bytes
    }
    fn claim(&mut self, c: u16, v: &Value, fault: PlayFault) -> Vec<u8> {
        let rules = play::rules().unwrap();
        let mut ack =
            json!({"code":1,"flag":1,"result":1,"msg":"accepted","id":v["id"],"type":v["type"]});
        let rewards = match c {
            25215 => {
                if fault != PlayFault::WrongState {
                    self.base.pages.get_mut(&25200).unwrap()["chapter_info"][0]["award_info"][0]
                        ["flag"] = json!(2);
                }
                ack["award_info"] = json!([{"id":1,"flag":2}]);
                play::pairs(&rules["heaven"]["1"]["awards"]["1"]["reward"]).unwrap()
            }
            24915 => {
                if fault != PlayFault::WrongState {
                    self.base.pages.get_mut(&24900).unwrap()["lev_reward"][0]["flag"] = json!(2);
                }
                ack["lev_reward"] = json!([{"lev":2,"flag":2}]);
                play::pairs(&rules["elite"]["2"]["award"]).unwrap()
            }
            24953 | 28617 => {
                let q = if c == 24953 { 24952 } else { 28616 };
                if fault != PlayFault::WrongState {
                    self.base.pages.get_mut(&q).unwrap()["list"] =
                        json!([{"id":v["id"],"award_status":1,"rmb_award_status":0}]);
                }
                play::pairs(if c == 24953 {
                    &rules["eliteOrder"]["1"]["1"]
                } else {
                    &rules["planes"]["1"]["1"]["reward"]
                })
                .unwrap()
            }
            24221 => {
                if fault != PlayFault::WrongState {
                    self.base.pages.get_mut(&24220).unwrap()["guild_war_box"][0] = json!({"order":1,"rid":self.rid,"sid":"ns_300","name":"Fixture","item_id":10030,"item_num":2});
                }
                BTreeMap::from([(10030, 2)])
            }
            26506 => {
                if fault != PlayFault::WrongState {
                    self.base.pages.get_mut(&26500).unwrap()["sprite_hatchs"][0]["state"] =
                        json!(0);
                }
                ack["awards"] = json!([{"item_bid":10030,"item_num":2}]);
                BTreeMap::from([(10030, 2)])
            }
            23904 => {
                let kind = v["type"].as_u64().unwrap() as u32;
                if fault != PlayFault::WrongState {
                    self.endless.get_mut(&kind).unwrap()["rewarded"] = json!([{"id":1}]);
                    self.endless.get_mut(&kind).unwrap()["status"] = json!(0);
                }
                play::pairs(&rules["endless"][kind.to_string()][0]["items"]).unwrap()
            }
            13317 => {
                let mode = v["code"].as_u64().unwrap();
                let page = self.base.pages.get_mut(&13300).unwrap();
                if fault != PlayFault::WrongState {
                    page[if mode == 0 {
                        "present_count"
                    } else {
                        "draw_count"
                    }] = json!(0);
                    page["friend_list"][0][if mode == 0 { "is_present" } else { "is_draw" }] =
                        json!(if mode == 0 { 1 } else { 2 });
                }
                ack["type"] = json!(mode);
                ack["list"] = json!([{"rid":40,"srv_id":"ns_301","is_present":page["friend_list"][0]["is_present"],"is_draw":page["friend_list"][0]["is_draw"]}]);
                BTreeMap::from([(14, 5)])
            }
            _ => panic!("unexpected chains mutation {c}"),
        };
        if fault != PlayFault::NoCredit {
            self.award(rewards);
        }
        frame(c, native(c, ack))
    }
}
#[derive(Default)]
struct PlayTrace {
    commands: Vec<u16>,
    writes: Vec<(u16, Value)>,
    controls: Vec<u16>,
    partial: Vec<u16>,
}
async fn play_peer(
    peer: &mut TcpStream,
    w: &mut PlayWorld,
    fault: PlayFault,
    started: Instant,
    source: &Path,
) -> PlayTrace {
    let mut trace = PlayTrace::default();
    loop {
        let mut head = [0; 4];
        if tokio::time::timeout(Duration::from_secs(180), peer.read_exact(&mut head))
            .await
            .expect("additional native peer watchdog")
            .is_err()
        {
            break;
        }
        let len = u32::from_be_bytes(head) as usize;
        let mut body = vec![0; len];
        let mut have = 0;
        while have < len {
            match peer.read(&mut body[have..]).await {
                Ok(0) | Err(_) => break,
                Ok(n) => have += n,
            }
        }
        if have < 2 {
            break;
        }
        let c = u16::from_be_bytes(body[..2].try_into().unwrap());
        if have < len {
            trace.partial.push(c);
            break;
        }
        if c == 1197 {
            continue;
        }
        let v = decoded(&Request111 {
            command: c,
            body: body[2..].to_vec(),
            complete: true,
            signature: needs_signature(c),
        });
        trace.commands.push(c);
        let mutation = matches!(
            c,
            25215 | 24915 | 24953 | 28617 | 24221 | 26506 | 23904 | 13317 | 28801 | 28803 | 29352
        );
        let mut reply = if mutation {
            trace.writes.push((c, v.clone()));
            w.used = true;
            if fault == PlayFault::MissingAck {
                peer.shutdown().await.unwrap();
                break;
            }
            if fault == PlayFault::Source {
                equal_replace(&source.join("task_params.json"));
            }
            if fault == PlayFault::Reject {
                frame(
                    c,
                    native(
                        c,
                        json!({"code":0,"flag":0,"result":0,"msg":"rejected","id":v["id"],"type":v["type"]}),
                    ),
                )
            } else {
                match c {
                    28801 => {
                        assert_eq!(
                            v,
                            json!({"id":5,"formation_type":1,"pos_info":[{"pos":1,"id":101}],"hallows_id":0})
                        );
                        let mut bytes = frame(c, native(c, json!({"flag":1,"msg":"accepted"})));
                        bytes.extend(w.init());
                        bytes
                    }
                    28803 => {
                        assert_eq!(v, json!({}));
                        if fault != PlayFault::WrongState {
                            w.base.pages.get_mut(&28800).unwrap()["time"] = json!(1);
                            let n = w.base.pages[&28800]["buy_time"].as_u64().unwrap();
                            w.base.pages.get_mut(&28800).unwrap()["buy_time"] = json!(n - 1);
                        }
                        let gold = w.base.wallet["gold"].as_u64().unwrap();
                        w.base.wallet["gold"] = json!(gold - 200);
                        let mut bytes = frame(c, native(c, json!({"flag":1,"msg":"accepted"})));
                        if fault!=PlayFault::NoPush {bytes.extend(frame(10302,w.base.wallet.clone()));}
                        bytes
                    }
                    29352 => {
                        let count = if v["type2"] == 2 { 10 } else { 1 };
                        assert_eq!(v["group_id"], 10);
                        let paid = v["type1"] == 2;
                        let cost = if count == 10 { 2700 } else { 300 };
                        let mut bytes = frame(
                            c,
                            native(
                                c,
                                json!({"code":1,"msg":"accepted","left_cnt":w.base.pages[&16603]["args"][1]["args_val"].as_u64().unwrap()-if paid&&fault!=PlayFault::WrongState{count}else{0}}),
                            ),
                        );
                        if paid {
                            let gold = w.base.wallet["gold"].as_u64().unwrap();
                            w.base.wallet["gold"] = json!(gold - cost);
                            bytes.extend(frame(
                                10305,
                                native(10305, json!({"assets":[{"label":3,"val":gold-cost}]})),
                            ));
                            if fault != PlayFault::WrongState {
                                let n = w.base.pages[&16603]["args"][1]["args_val"]
                                    .as_u64()
                                    .unwrap();
                                w.base.pages.get_mut(&16603).unwrap()["args"][1]["args_val"] =
                                    json!(n - count);
                            }
                        } else {
                            let bag = w.base.bags.get_mut(&10500).unwrap();
                            bag[0]["quantity"] =
                                json!(bag[0]["quantity"].as_u64().unwrap() - count);
                            bytes.extend(frame(
                                10500,
                                native(
                                    10500,
                                    json!({"volume":1000,"open_times":0,"item_list":bag}),
                                ),
                            ));
                        }
                        if fault != PlayFault::NoCredit {
                            w.award(BTreeMap::from([(500201, count), (1, 100), (3, 50)]));
                        }
                        if fault != PlayFault::NoPush {
                            bytes.extend(frame(10302, w.base.wallet.clone()));
                        }
                        bytes
                    }
                    _ => w.claim(c, &v, fault),
                }
            }
        } else if matches!(c, 20001 | 20028 | 20022 | 20019 | 20005 | 10958) {
            trace.controls.push(c);
            match c {
                20001 | 20028 => {
                    let mut bytes = frame(c, native(c, json!({"code":1,"msg":"ready"})));
                    bytes.extend(frame(
                        20002,
                        native(20002, json!({"combat_type":41,"action_count":1})),
                    ));
                    bytes
                }
                20022 => frame(c, native(c, json!({"code":1}))),
                20019 => frame(
                    20004,
                    native(20004, json!({"combat_type":41,"action_count":1})),
                ),
                20005 => w.finish(fault),
                _ => vec![],
            }
        } else {
            match c {
                1199 => frame(
                    c,
                    native(
                        c,
                        json!({"time":w.base.now+started.elapsed().as_secs()as u32+if w.used&&fault==PlayFault::Day{86400}else{0}}),
                    ),
                ),
                10300 => {
                    let mut bytes = frame(
                        10301,
                        native(
                            10301,
                            json!({"rid":if w.used&&fault==PlayFault::ForeignRole{99}else{w.rid},"srv_id":"ns_300","name":"Fixture","lev":80}),
                        ),
                    );
                    bytes.extend(frame(10302, w.base.wallet.clone()));
                    bytes
                }
                10500..=10503 => frame(
                    c,
                    native(
                        c,
                        json!({"volume":1000,"open_times":0,"item_list":w.base.bags[&c]}),
                    ),
                ),
                16601 => frame(
                    c,
                    native(
                        c,
                        json!({"holiday_list":if fault==PlayFault::Absent{vec![]}else{w.base.events.clone()}}),
                    ),
                ),
                23903 => frame(c, w.endless[&(v["type"].as_u64().unwrap() as u32)].clone()),
                11211 => {
                    assert_eq!(v, json!({"type":33}));
                    frame(
                        c,
                        native(
                            c,
                            json!({"type":33,"formation_type":1,"pos_info":[{"pos":1,"id":101}],"hallows_id":0}),
                        ),
                    )
                }
                11025 if fault==PlayFault::Grouped=>{
                    let mut bytes=frame(11025,native(11025,json!({"partners":[{"partner_id":101,"bid":10001,"power":0},{"partner_id":102,"bid":10002,"power":200}]})));
                    bytes.extend(frame(11025,native(11025,json!({"partners":[{"partner_id":101,"bid":10001,"power":100}]}))));bytes
                },
                11025 => frame(
                    c,
                    native(
                        c,
                        json!({"partners":[{"partner_id":101,"bid":10001,"power":100}]}),
                    ),
                ),
                20030 => frame(
                    c,
                    native(c, json!({"is_in_combat":u8::from(fault==PlayFault::Busy)})),
                ),
                _ => frame(
                    c,
                    w.base
                        .pages
                        .get(&c)
                        .unwrap_or_else(|| panic!("unexpected additional query {c}"))
                        .clone(),
                ),
            }
        };
        if mutation && fault == PlayFault::GoldDip {
            let gold = w.base.wallet["gold"].as_u64().unwrap();
            reply.extend(frame(
                10305,
                native(10305, json!({"assets":[{"label":3,"val":gold-1}]})),
            ));
            reply.extend(frame(
                10305,
                native(10305, json!({"assets":[{"label":3,"val":gold}]})),
            ));
        }
        if peer.write_all(&reply).await.is_err() {
            break;
        }
        if c == 20005 && fault == PlayFault::NoResult {
            peer.shutdown().await.unwrap();
            break;
        }
    }
    trace
}
struct PlayRun {
    result: Result<crate::free_rewards::ResultSummary, String>,
    trace: PlayTrace,
    _seed: Option<tempfile::TempDir>,
    _root: tempfile::TempDir,
    source: PathBuf,
    free: PathBuf,
    path: PathBuf,
}
#[inline(never)]
fn play_run(
    mut world: PlayWorld,
    options: Value,
    fault: PlayFault,
    shared: Option<(PathBuf, PathBuf)>,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = PlayRun>>> {
    Box::pin(async move {
        if fault == PlayFault::Exchange {
            world.base.pages.get_mut(&16603).unwrap()["remain_sec"] = json!(86400);
        }
        let seed = shared.is_none().then(|| tempfile::tempdir().unwrap());
        let params = json!({"arena":options235(0),(world.task):options});
        let folder = shared.or_else(|| {
            let seed = seed.as_ref().unwrap();
            let source = seed.path().join("legacy");
            fs::create_dir(&source).unwrap();
            fs::write(
                source.join("task_params.json"),
                serde_json::to_vec(&params).unwrap(),
            )
            .unwrap();
            let mut care = explicit_care(10000);
            care["spending"]["day_limit"]=json!(if fault==PlayFault::Policy440 {440}else{10000});
            care["spending"]["categories"]["other"] = json!(10000);
            fs::write(
                source.join("unattended_settings.json"),
                serde_json::to_vec(&care).unwrap(),
            )
            .unwrap();
            fs::write(source.join("unattended.lock"), b"").unwrap();
            Some((source, seed.path().join("free-rewards-v1.sqlite3")))
        });
        let alias = if seed.is_some() {
            "recruit71"
        } else {
            "additional-alias"
        };
        let f = fixture_as(params, world.rid, world.base.now, folder, alias).await;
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
        if fault == PlayFault::Prepared {
            http.repeat_first_pending_for_fixture(1);
        }
        let free = execution.reward_admission().journal_path.clone();
        let mut peer = peer.unwrap();
        let _reset = crate::transport::additional_play_native::HookReset;
        if fault == PlayFault::Partial {
            crate::transport::additional_play_native::partial_next(29352);
        }
        let task = world.task;
        let rid = world.rid;
        let caller = async {
            let batch = if fault == PlayFault::Prepared {
                service
                    .run_prepared_tasks(vec![task.into()], 7, rid, "ns_300".into(), execution)
                    .await
            } else {
                service
                    .run_admitted_tasks(vec![task.into()], 7, rid, "ns_300".into(), execution)
                    .await
            };
            let result = batch.map(|mut b| {
                assert_eq!(b.results.len(), 1);
                b.results.remove(0)
            });
            service.disconnect().await;
            result
        };
        let (result, (), trace) = tokio::join!(
            caller,
            actor.unwrap().run(),
            play_peer(&mut peer, &mut world, fault, native_started, &source)
        );
        if !result
            .as_ref()
            .is_ok_and(|r| !matches!(r.kind, Kind::Failed | Kind::Pending))
        {
            eprintln!("[additional-native] task={task} fault={fault:?} result={:?} commands={:?} writes={:?} controls={:?}",result.as_ref().map(|r|(&r.kind,r.done,&r.detail)),trace.commands,trace.writes,trace.controls);
        }
        assert_eq!(http.completed().0, 0);
        assert_eq!(fs::read(source.join("task_params.json")).unwrap(), original);
        assert_eq!(
            fs::read(root.path().join("settings.protected")).unwrap(),
            protected
        );
        let path = source.join("diamond_spending.sqlite3");
        PlayRun {
            result,
            trace,
            _seed: seed,
            _root: root,
            source,
            free,
            path,
        }
    })
}
fn play_rows(path: &Path) -> Vec<(String, String)> {
    if !path.exists() {
        return vec![];
    }
    let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    if !db
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='additional_play_attempts_v1')",
            [],
            |r| r.get::<_, bool>(0),
        )
        .unwrap()
    {
        return vec![];
    }
    let mut q = db
        .prepare("SELECT id,record_json FROM additional_play_attempts_v1 ORDER BY rowid")
        .unwrap();
    let rows = q
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .collect::<rusqlite::Result<Vec<_>>>()
        .unwrap();
    rows
}
fn play_states(rows: &[(String, String)]) -> Vec<String> {
    rows.iter()
        .map(|(_, raw)| {
            serde_json::from_str::<Value>(raw).unwrap()["state"]
                .as_str()
                .unwrap()
                .into()
        })
        .collect()
}
fn totem_options(payment: u32, times: u32, rounds: u32) -> Value {
    json!({"dry_run":false,"allow_items":true,"allow_diamonds":true,"use_type":payment,"times":times,"rounds":rounds,"max_diamonds":10000})
}

#[inline(never)]
fn additional_play_local_run<'a>(
    root: &'a Path,
    account: &'a str,
    mut world: PlayWorld,
    fault: PlayFault,
) -> std::pin::Pin<
    Box<
        dyn std::future::Future<
                Output = (Result<crate::free_rewards::ResultSummary, String>, PlayTrace),
            > + 'a,
    >,
> {
    Box::pin(async move {
        let source = root.join("legacy");
        let saved = [root.join("settings.protected"), root.join("accounts.protected")];
        let before = saved.each_ref().map(|path| fs::read(path).unwrap());
        let (authority, actor, mut peer, started) =
            Box::pin(local_play_context(root, account, world.base.now)).await;
        let (service, execution, http) = authority.arena315_into_service().await;
        http.repeat_first_pending_for_fixture(1);
        let task = world.task;
        let caller = async {
            let result = service
                .run_prepared_tasks(vec![task.into()], 7, 7, "ns_300".into(), execution)
                .await
                .map(|mut batch| {
                    assert_eq!(batch.results.len(), 1);
                    batch.results.remove(0)
                });
            service.disconnect().await;
            result
        };
        let (result, (), trace) = tokio::join!(
            Box::pin(caller),
            Box::pin(actor.run()),
            Box::pin(play_peer(&mut peer, &mut world, fault, started, &source))
        );
        assert_eq!(http.completed().0, 0);
        assert_eq!(saved.each_ref().map(|path| fs::read(path).unwrap()), before);
        assert!(!source.join("task_params.json").exists());
        assert!(!source.join("unattended_settings.json").exists());
        (result, trace)
    })
}

#[tokio::test]
async fn additional_play_local_workspace_chains_claims_in_all_seven_original_phases() {
    let root = local_play_workspace("chains", json!({}));
    let (result, trace) = additional_play_local_run(
        root.path(),
        LOCAL_PLAY_ACCOUNTS[0],
        PlayWorld::new("chains"),
        PlayFault::None,
    )
    .await;
    let row = result.unwrap();
    assert_eq!(row.kind, Kind::Completed, "{}", row.detail);
    assert_eq!(row.done, 13);
    assert_eq!(
        trace.writes.iter().map(|(command, _)| *command).collect::<Vec<_>>(),
        [25215, 24915, 24953, 28617, 24221, 26506, 23904, 23904, 23904, 23904, 23904, 13317, 13317]
    );
    let path = root.path().join("legacy/diamond_spending.sqlite3");
    assert_eq!(play_states(&play_rows(&path)), vec!["complete"; 13]);
}

#[tokio::test]
async fn additional_play_local_workspace_valentine_uses_saved_formation_and_free_count() {
    let root = local_play_workspace("valentine", json!({"max_fights": 1}));
    let (result, trace) = additional_play_local_run(
        root.path(),
        LOCAL_PLAY_ACCOUNTS[0],
        PlayWorld::new("valentine"),
        PlayFault::None,
    )
    .await;
    let row = result.unwrap();
    assert_eq!(row.kind, Kind::Completed, "{}", row.detail);
    assert_eq!(row.done, 1);
    assert_eq!(trace.writes.len(), 1);
    assert_eq!(trace.writes[0].0, 28801);
    assert!(trace.controls.contains(&20001));
    let path = root.path().join("legacy/diamond_spending.sqlite3");
    assert_eq!(play_states(&play_rows(&path)), ["complete"]);
}

#[tokio::test]
async fn additional_play_local_workspace_totem_preserves_preview_and_explicit_item_choice() {
    for (options, write) in [
        (json!({}), false),
        (json!({"dry_run": false, "allow_items": true, "use_type": 1}), true),
    ] {
        let root = local_play_workspace("totem", options);
        let (result, trace) = additional_play_local_run(
            root.path(),
            LOCAL_PLAY_ACCOUNTS[0],
            PlayWorld::new("totem"),
            PlayFault::None,
        )
        .await;
        let row = result.unwrap();
        let path = root.path().join("legacy/diamond_spending.sqlite3");
        if write {
            assert_eq!(row.kind, Kind::Completed, "{}", row.detail);
            assert_eq!(row.done, 1);
            assert_eq!(trace.writes, [(29352, json!({"group_id": 10, "type1": 1, "type2": 1}))]);
            assert_eq!(play_states(&play_rows(&path)), ["complete"]);
        } else {
            assert_eq!(row.kind, Kind::Queried, "{}", row.detail);
            assert!(trace.writes.is_empty());
            assert!(!path.exists());
        }
    }
}

#[tokio::test]
async fn additional_play_replacement_allows_confirmed_item_use_but_refuses_unknown_without_a_debit() {
    for (fault, state, kind) in [
        (PlayFault::None, "complete", Kind::Completed),
        (PlayFault::MissingAck, "wire_entered", Kind::Pending),
    ] {
        let root = local_play_workspace(
            "totem",
            json!({"dry_run":false,"allow_items":true,"use_type":1}),
        );
        let (result, trace) = additional_play_local_run(
            root.path(),
            LOCAL_PLAY_ACCOUNTS[0],
            PlayWorld::new("totem"),
            fault,
        )
        .await;
        let row = result.unwrap();
        assert_eq!(row.kind, kind, "{}", row.detail);
        assert_eq!(trace.writes, [(29352, json!({"group_id": 10, "type1": 1, "type2": 1}))]);

        let settings = root.path().join("settings.protected");
        let accounts = root.path().join("accounts.protected");
        let ledger = root.path().join("legacy/diamond_spending.sqlite3");
        assert_eq!(play_states(&play_rows(&ledger)), [state]);
        let db = Connection::open_with_flags(&ledger, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        assert!(!crate::diamond_ledger::has_pending_entries(&db).unwrap());
        drop(db);

        let files = [&settings, &accounts, &ledger];
        let original = files.map(|path| fs::read(path).unwrap());
        let store = Store::new(settings.clone());
        if fault == PlayFault::MissingAck {
            assert!(matches!(
                crate::economic::guildboss::replacement_guard(&ledger),
                Err(crate::economic::Error::Pending)
            ));
            assert!(store.guildboss_replacement_guard().is_err());
        } else {
            let guard = store.guildboss_replacement_guard().unwrap();
            guard.recheck().unwrap();
        }
        assert_eq!(files.map(|path| fs::read(path).unwrap()), original);
    }
}

#[tokio::test]
async fn additional_play_local_workspace_paid_totem_respects_budget_and_keeps_unknown_by_role() {
    let root = local_play_workspace("totem", totem_options(2, 1, 2));
    let store = Store::new(root.path().join("settings.protected"));
    let saved = store.snapshot().unwrap();
    store.save_care(saved.revision.as_deref(), None, explicit_care(440)).unwrap();
    let path = root.path().join("legacy/diamond_spending.sqlite3");

    let (result, trace) = additional_play_local_run(
        root.path(),
        LOCAL_PLAY_ACCOUNTS[0],
        PlayWorld::new("totem"),
        PlayFault::None,
    )
    .await;
    let row = result.unwrap();
    assert_eq!(row.done, 1, "{}", row.detail);
    assert_eq!(trace.writes, [(29352, json!({"group_id": 10, "type1": 2, "type2": 1}))]);
    assert_eq!(play_states(&play_rows(&path)), ["complete"]);
    let db = Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let paid: (u64, Option<u64>, String) = db
        .query_row("SELECT reserved,spent,state FROM entries", [], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })
        .unwrap();
    assert_eq!(paid, (300, Some(300), "confirmed".into()));
    drop(db);

    let mut next_day = PlayWorld::new("totem");
    next_day.base.now = NOW + 86400;
    let (result, trace) = additional_play_local_run(
        root.path(),
        LOCAL_PLAY_ACCOUNTS[0],
        next_day,
        PlayFault::MissingAck,
    )
    .await;
    assert_eq!(result.unwrap().kind, Kind::Pending);
    assert_eq!(trace.writes.len(), 1);
    let original = play_rows(&path);
    assert_eq!(play_states(&original), ["complete", "wire_entered"]);
    let mut later = PlayWorld::new("totem");
    later.base.now = NOW + 172800;
    let (_, retry) = additional_play_local_run(
        root.path(),
        LOCAL_PLAY_ACCOUNTS[1],
        later,
        PlayFault::None,
    )
    .await;
    assert!(retry.writes.is_empty());
    assert_eq!(play_rows(&path), original);
    crate::economic::assert_combination_pending_original(&path, 7, "ns_300", true);
}

#[tokio::test]
async fn additional_play_chains_all_seven_full_public_workflows_and_exact_order() {
    let run = play_run(PlayWorld::new("chains"), json!({}), PlayFault::None, None).await;
    let row = run.result.unwrap();
    assert_eq!(row.kind, Kind::Completed, "{}", row.detail);
    assert_eq!(row.done, 13);
    assert_eq!(
        run.trace.writes.iter().map(|(c, _)| *c).collect::<Vec<_>>(),
        [
            25215, 24915, 24953, 28617, 24221, 26506, 23904, 23904, 23904, 23904, 23904, 13317,
            13317
        ]
    );
    assert_eq!(play_states(&play_rows(&run.path)), vec!["complete"; 13]);
    assert!(run
        .trace
        .writes
        .iter()
        .filter(|(c, _)| *c == 24953 || *c == 28617)
        .all(|(_, v)| v.as_object().unwrap().len() == 1));
}
#[tokio::test]
async fn additional_play_chains_preview_keeps_all_sources_without_any_mutation() {
    let run = play_run(
        PlayWorld::new("chains"),
        json!({"dry_run":"false"}),
        PlayFault::None,
        None,
    )
    .await;
    assert_eq!(run.result.unwrap().kind, Kind::Queried);
    assert!(run.trace.writes.is_empty());
    assert!(play_rows(&run.path).is_empty());
    for c in [25200, 24900, 24952, 28616, 24220, 26500, 23903, 13300] {
        assert!(run.trace.commands.contains(&c));
    }
}
#[tokio::test]
async fn additional_play_valentine_two_free_fights_use_saved33_without_skip_or_save() {
    let run = play_run(
        PlayWorld::new("valentine"),
        json!({}),
        PlayFault::None,
        None,
    )
    .await;
    let row = run.result.unwrap();
    assert_eq!(row.kind, Kind::Completed, "{}", row.detail);
    assert_eq!(row.done, 2);
    assert_eq!(
        run.trace.writes.iter().map(|(c, _)| *c).collect::<Vec<_>>(),
        [28801, 28801]
    );
    assert_eq!(play_states(&play_rows(&run.path)), ["complete", "complete"]);
    assert!(run.trace.controls.contains(&20001));
    assert!(!run
        .trace
        .commands
        .iter()
        .any(|c| [28802, 20062, 11212].contains(c)));
}
#[tokio::test]
async fn additional_play_valentine_explicit200_buy_then_same_native_fight() {
    let mut world = PlayWorld::new("valentine");
    world.base.pages.get_mut(&28800).unwrap()["time"] = json!(0);
    let run = play_run(
        world,
        json!({"max_fights":1,"allow_buy":true,"max_buy":1,"max_diamonds":200}),
        PlayFault::None,
        None,
    )
    .await;
    let row = run.result.unwrap();
    assert_eq!(row.kind, Kind::Completed, "{}", row.detail);
    assert_eq!(row.done, 1);
    assert_eq!(
        run.trace.writes.iter().map(|(c, _)| *c).collect::<Vec<_>>(),
        [28803, 28801]
    );
    let db = Connection::open_with_flags(&run.path, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let paid: (u64, u64, String) = db
        .query_row("SELECT reserved,spent,state FROM entries", [], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })
        .unwrap();
    assert_eq!(paid, (200, 200, "confirmed".into()));
}
#[tokio::test]
async fn additional_play_valentine_preview_zero_absent_and_busy_do_not_write() {
    for (options, fault) in [
        (json!({"dry_run":true}), PlayFault::None),
        (json!({"max_fights":0}), PlayFault::None),
        (json!({}), PlayFault::Absent),
        (json!({}), PlayFault::Busy),
    ] {
        let run = play_run(PlayWorld::new("valentine"), options, fault, None).await;
        assert!(run.trace.writes.is_empty());
        assert!(play_rows(&run.path).is_empty());
        if fault != PlayFault::Busy {
            assert!(!run.trace.commands.contains(&11211));
            assert!(!run.trace.commands.contains(&11025));
        }
    }
}
#[tokio::test]
async fn additional_play_totem_item_single_ten_and_paid_single_ten_confirm_all_resources() {
    for (payment, count) in [(1, 1), (1, 10), (2, 1), (2, 10)] {
        let run = play_run(
            PlayWorld::new("totem"),
            totem_options(payment, count, 1),
            PlayFault::None,
            None,
        )
        .await;
        let row = run.result.unwrap();
        assert_eq!(row.kind, Kind::Completed, "{}", row.detail);
        assert_eq!(row.done, count as usize);
        assert_eq!(run.trace.writes.len(), 1);
        assert_eq!(play_states(&play_rows(&run.path)), ["complete"]);
        if payment == 2 {
            let db =
                Connection::open_with_flags(&run.path, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
            let cost = if count == 10 { 2700 } else { 300 };
            let values: (u64, u64, u64) = db
                .query_row("SELECT reserved,spent,income FROM entries", [], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?))
                })
                .unwrap();
            assert_eq!(values, (cost, cost, 50));
        }
    }
}
#[tokio::test]
async fn additional_play_totem_round_limit_quota_exchange_default_off_and_zero() {
    let run = play_run(
        PlayWorld::new("totem"),
        totem_options(2, 1, 2),
        PlayFault::None,
        None,
    )
    .await;
    assert_eq!(run.result.unwrap().done, 2);
    assert_eq!(run.trace.writes.len(), 2);
    for (options, fault) in [
        (json!({}), PlayFault::None),
        (json!({"dry_run":false}), PlayFault::None),
        (totem_options(1, 0, 1), PlayFault::None),
        (totem_options(1, 1, 0), PlayFault::None),
        (totem_options(1, 1, 1), PlayFault::Exchange),
        (totem_options(1, 1, 1), PlayFault::Absent),
    ] {
        let run = play_run(PlayWorld::new("totem"), options, fault, None).await;
        assert!(run.trace.writes.is_empty());
        assert!(play_rows(&run.path).is_empty());
    }
    let mut world = PlayWorld::new("totem");
    world.base.pages.get_mut(&16603).unwrap()["args"][1]["args_val"] = json!(9);
    let run = play_run(world, totem_options(2, 10, 1), PlayFault::None, None).await;
    assert!(run.trace.writes.is_empty());
}
#[tokio::test]
async fn additional_play_unknown_write_alias_next_day_keeps_original_other_role_runs() {
    let run = play_run(
        PlayWorld::new("totem"),
        totem_options(1, 1, 1),
        PlayFault::MissingAck,
        None,
    )
    .await;
    let original = play_rows(&run.path);
    assert_eq!(play_states(&original), ["wire_entered"]);
    for now in [NOW, NOW + 86400] {
        let mut world = PlayWorld::new("totem");
        world.base.now = now;
        let again = play_run(
            world,
            totem_options(1, 1, 1),
            PlayFault::None,
            Some((run.source.clone(), run.free.clone())),
        )
        .await;
        assert!(again.trace.writes.is_empty());
        assert_eq!(play_rows(&run.path), original);
    }
    crate::economic::assert_combination_pending_original(&run.path, 7, "ns_300", true);
    crate::economic::assert_combination_pending_original(&run.path, 9, "ns_300", false);
    let mut world = PlayWorld::new("totem");
    world.rid = 9;
    let other = play_run(
        world,
        totem_options(1, 1, 1),
        PlayFault::None,
        Some((run.source.clone(), run.free.clone())),
    )
    .await;
    assert_eq!(other.result.unwrap().kind, Kind::Completed);
    assert_eq!(play_rows(&run.path)[0], original[0]);
}
#[tokio::test]
async fn additional_play_all_three_state_credit_source_role_day_and_gross_refund_faults_stay_unknown(
) {
    for task in ["chains", "valentine", "totem"] {
        for fault in [
            PlayFault::WrongState,
            PlayFault::NoCredit,
            PlayFault::GoldDip,
            PlayFault::ForeignRole,
            PlayFault::Day,
            PlayFault::Source,
        ] {
            let options = if task == "totem" {
                totem_options(2, 1, 1)
            } else {
                json!({})
            };
            let run = play_run(PlayWorld::new(task), options, fault, None).await;
            assert_eq!(run.trace.writes.len(), 1, "{task} {fault:?}");
            let states = play_states(&play_rows(&run.path));
            assert_eq!(states.len(), 1, "{task} {fault:?}");
            assert!(
                states[0] != "complete" && states[0] != "not_sent",
                "{task} {fault:?}"
            );
        }
    }
}
#[tokio::test]
async fn additional_play_valentine_type41_result_target_and_missing_result_stay_unknown() {
    for fault in [PlayFault::WrongTarget, PlayFault::NoResult] {
        let run = play_run(
            PlayWorld::new("valentine"),
            json!({"max_fights":1}),
            fault,
            None,
        )
        .await;
        assert_eq!(run.trace.writes.len(), 1);
        assert_ne!(play_states(&play_rows(&run.path)), ["complete"]);
    }
}
#[tokio::test]
async fn additional_play_totem_requires_new10302_push_and_actual_partial_write_stays_unknown() {
    for fault in [PlayFault::NoPush, PlayFault::Partial] {
        let run = play_run(PlayWorld::new("totem"), totem_options(1, 1, 1), fault, None).await;
        assert_eq!(run.trace.writes.len() + run.trace.partial.len(), 1);
        let states = play_states(&play_rows(&run.path));
        assert_eq!(states.len(), 1);
        assert!(states[0] != "complete" && states[0] != "not_sent");
    }
}
#[tokio::test]
async fn additional_play_explicit_rejection_requires_independent_unchanged_snapshot() {
    for task in ["chains", "valentine", "totem"] {
        let options = if task == "totem" {
            totem_options(1, 1, 1)
        } else {
            json!({})
        };
        let run = play_run(PlayWorld::new(task), options, PlayFault::Reject, None).await;
        assert_eq!(run.trace.writes.len(), 1);
        assert_eq!(play_states(&play_rows(&run.path)), ["rejected"]);
    }
}

#[tokio::test]
async fn additional_play_prepared_desktop_route_uses_original_saved_source_and_public_sender() {
    let run = play_run(
        PlayWorld::new("valentine"),
        json!({"max_fights":1}),
        PlayFault::Prepared,
        None,
    )
    .await;
    let row = run.result.unwrap();
    assert_eq!(row.kind, Kind::Completed, "{}", row.detail);
    assert_eq!(row.done, 1);
    assert_eq!(play_states(&play_rows(&run.path)), ["complete"]);
}

#[tokio::test]
async fn additional_play_chains_known_unsent_chain_error_keeps_confirmed_prefix_and_continues() {
    let mut world = PlayWorld::new("chains");
    world.base.pages.get_mut(&25200).unwrap()["chapter_info"][0]["id"] = json!(999999);
    let run = play_run(world, json!({}), PlayFault::None, None).await;
    let row = run.result.unwrap();
    assert_eq!(row.kind, Kind::Failed);
    assert_eq!(row.done, 12);
    assert_eq!(run.trace.writes.len(), 12);
    assert!(!run.trace.writes.iter().any(|(c, _)| *c == 25215));
    assert_eq!(play_states(&play_rows(&run.path)), vec!["complete"; 12]);
}

#[tokio::test]async fn additional_play_valentine_same_window_partner_groups_upsert_before_using_saved33(){let run=play_run(PlayWorld::new("valentine"),json!({"max_fights":1}),PlayFault::Grouped,None).await;let row=run.result.unwrap();assert_eq!(row.kind,Kind::Completed,"{}",row.detail);assert_eq!(row.done,1);assert_eq!(play_states(&play_rows(&run.path)),["complete"]);}
#[tokio::test]async fn additional_play_valentine_buy_and_asset_reward_need_new_push_not_only_final_asset_read(){for purchase in[false,true]{let mut world=PlayWorld::new("valentine");if purchase{world.base.pages.get_mut(&28800).unwrap()["time"]=json!(0);}let run=play_run(world,json!({"max_fights":1,"allow_buy":purchase,"max_buy":u8::from(purchase),"max_diamonds":200}),PlayFault::NoPush,None).await;assert_eq!(run.trace.writes.len(),1);let states=play_states(&play_rows(&run.path));assert_eq!(states.len(),1);assert!(states[0]!="complete"&&states[0]!="not_sent");}}
#[tokio::test]async fn additional_play_totem_cards_in_other_storage_do_not_authorize_a_main_bag_draw(){let mut world=PlayWorld::new("totem");world.base.bags.insert(10500,vec![]);world.base.bags.insert(10501,vec![item(10501,1,500098,20)]);let run=play_run(world,totem_options(1,1,1),PlayFault::None,None).await;assert!(run.trace.writes.is_empty());assert!(play_rows(&run.path).is_empty());}

#[tokio::test]async fn additional_play_totem_original440_policy_still_blocks_second300_draw(){let run=play_run(PlayWorld::new("totem"),totem_options(2,1,2),PlayFault::Policy440,None).await;let row=run.result.unwrap();assert_eq!(row.done,1);assert_ne!(row.kind,Kind::Completed);assert_eq!(run.trace.writes.len(),1);assert_eq!(play_states(&play_rows(&run.path)),["complete"]);let db=Connection::open_with_flags(&run.path,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();assert_eq!(db.query_row("SELECT SUM(spent) FROM entries",[],|r|r.get::<_,u64>(0)).unwrap(),300);}
