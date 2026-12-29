//! Original prepared LoginService, real Actor/TCP and durable SQLite workflow.
use super::*;
use crate::guild_modes as domain;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum GuildFault {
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
    Loss,
    Rejected,
}
struct GuildWorld {
    task: &'static str,
    rid: u32,
    now: u32,
    wallet: Value,
    pages: std::collections::BTreeMap<u16, Value>,
    writes: u32,
    frames: u32,
    race_frames: u32,
    battle: Option<(u32, u32)>,
    groups: Option<Vec<Value>>,
    variable_box: bool,
    old_receipt: Option<&'static str>,
}
impl GuildWorld {
    fn new(task: &'static str) -> Self {
        let mut out = Self {
            task,
            rid: 7,
            now: NOW,
            wallet: native(
                10302,
                json!({"lev":80,"gold":10000,"red_gold":10,"coin":100000,"energy":100,"energy_max":50000}),
            ),
            pages: Default::default(),
            writes: 0,
            frames: 6,
            race_frames: 0,
            battle: None,
            groups: None,
            variable_box: false,
            old_receipt: None,
        };
        let seat = json!({"pos":1,"rid":80,"srv_id":"ns_301","name":"Enemy","power":100,"hp":9,"hp_max":9,"status":0});
        for (c, v) in [
            (
                21300,
                json!({"fid":1,"max_id":1,"count":2,"buy_count":0,"info":[{"boss_id":1,"hp":10000}],"combat_info":[{"boss_id":1,"dps":0}]}),
            ),
            (
                24204,
                json!({"status":4,"flag":1,"start_time":NOW-60,"end_time":NOW+3600}),
            ),
            (
                24220,
                json!({"result":1,"status":1,"end_time":NOW+3600,"guild_war_box":[{"order":1,"rid":0,"sid":"","name":"","item_id":3,"item_num":5}]}),
            ),
            (
                24200,
                json!({"count":0,"result":0,"g_id":1,"g_sid":"ns_301","gname1":"Ours","gname2":"Theirs","defense":[seat.clone()]}),
            ),
            (24201, seat.clone()),
            (24208, json!({"hp":9,"defense":[seat.clone()]})),
            (24213, json!({"ranks":[]})),
            (20030, json!({"is_in_combat":0})),
            (
                10400,
                json!({"quest_list":[{"id":90013,"finish":0,"progress":[{"value":0,"target_val":3}]}]}),
            ),
            (
                11025,
                json!({"num":1,"partners":[{"partner_id":11,"bid":10001,"power":100,"lev":80,"star":5}]}),
            ),
        ] {
            out.pages.insert(c, native(c, v));
        }
        out
    }
    fn credit(&mut self, n: u32, fault: GuildFault) {
        if fault != GuildFault::NoResource {
            self.wallet["gold"] = json!(self.wallet["gold"].as_u64().unwrap() + u64::from(n));
        }
    }
    fn begin(&mut self, command: u16, values: &Value, fault: GuildFault) -> Vec<u8> {
        self.writes += 1;
        if fault == GuildFault::MissingAck {
            return vec![];
        }
        if fault == GuildFault::Rejected {
            return frame(
                command,
                if command == 24221 {
                    json!({"result":0})
                } else {
                    json!({"code":0})
                },
            );
        }
        let mut ack = if command == 24221 {
            json!({"result":1})
        } else {
            json!({"code":1})
        };
        let mut tail = vec![];
        match command {
            21312 => {
                let bought = self.pages[&21300]["buy_count"].as_u64().unwrap() as u32;
                let price = domain::buy_price(bought).unwrap();
                let red = self.wallet["red_gold"]
                    .as_u64()
                    .unwrap()
                    .min(u64::from(price));
                if fault != GuildFault::AckOnly {
                    self.wallet["red_gold"] =
                        json!(self.wallet["red_gold"].as_u64().unwrap() - red);
                    self.wallet["gold"] =
                        json!(self.wallet["gold"].as_u64().unwrap() - (u64::from(price) - red));
                    self.pages.get_mut(&21300).unwrap()["count"] = json!(1);
                    self.pages.get_mut(&21300).unwrap()["buy_count"] = json!(bought + 1);
                }
                ack = json!({"code":1,"type":1,"count":1,"buy_count":bought+1});
            }
            21317 => {
                assert_eq!(values["boss_id"], 1);
                self.race_frames += 1;
                if fault != GuildFault::AckOnly {
                    if self.race_frames % self.frames == 1 {
                        let count = self.pages[&21300]["count"].as_u64().unwrap();
                        self.pages.get_mut(&21300).unwrap()["count"] =
                            json!(count.saturating_sub(1));
                    }
                    self.credit(1, fault);
                }
                ack = json!({"code":1,"do_count":1,"all_dps":100+self.race_frames,"award_list":[{"bid":3,"num":1}],"target_role_name":"Boss"});
            }
            24221 => {
                assert_eq!(values["order"], 1);
                if fault != GuildFault::AckOnly {
                    let row = &mut self.pages.get_mut(&24220).unwrap()["guild_war_box"][0];
                    row["rid"] = json!(self.rid);
                    row["sid"] = json!("ns_300");
                    row["name"] = json!("Fixture");
                    if self.variable_box {
                        row["item_id"] = json!(3);
                        row["item_num"] = json!(5);
                        let page = self.pages.get_mut(&24220).unwrap();
                        page["status"] = json!(0);
                        page["guild_war_box"][1] = json!({"order":2,"rid":22,"sid":"ns_302","name":"Other","item_id":4,"item_num":2});
                    }
                    self.credit(5, fault);
                }
            }
            24202 | 21308 => {
                let combat = if command == 24202 { 16 } else { 9 };
                let difficulty = values.get("hp").and_then(Value::as_u64).unwrap_or(1) as u32;
                self.battle = Some((combat, difficulty));
                if command == 24202 {
                    ack["count"] = json!(self.pages[&24200]["count"].as_u64().unwrap() + 1);
                }
                tail = frame(
                    20027,
                    native(
                        20027,
                        json!({"combat_type":combat,"actor_role_name":"Fixture","target_role_name":if combat==16{"Enemy"}else{"Boss"},"objects":[{"group":1,"owner_id":self.rid,"owner_srv_id":"ns_300"}]}),
                    ),
                );
            }
            _ => panic!("unknown guild mutation {command}"),
        }
        if fault == GuildFault::WrongAck {
            ack[if command == 24221 { "result" } else { "code" }] = json!(0);
        }
        let mut bytes = frame(command, native(command, ack));
        bytes.extend(tail);
        if fault == GuildFault::DuplicateAck {
            bytes.extend(bytes.clone());
        }
        bytes
    }
    fn control(&mut self, command: u16, fault: GuildFault) -> Vec<u8> {
        let (combat, difficulty) = self.battle.unwrap();
        let target = if combat == 16 { "Enemy" } else { "Boss" };
        match command {
            20001 => {
                let mut out = frame(20001, json!({"code":1}));
                out.extend(frame(20002, json!({"combat_type":combat,"action_count":1})));
                out
            }
            20019 => frame(20004, json!({"combat_type":combat,"action_count":1})),
            20005 => {
                let result = if fault == GuildFault::Loss { 0 } else { 1 };
                if fault != GuildFault::AckOnly {
                    if combat == 16 {
                        let page = self.pages.get_mut(&24200).unwrap();
                        page["count"] = json!(page["count"].as_u64().unwrap() + 1);
                        if result == 1 {
                            page["defense"][0]["hp"] = json!(
                                page["defense"][0]["hp"].as_u64().unwrap() - u64::from(difficulty)
                            );
                        }
                        self.pages.get_mut(&24201).unwrap()["hp"] =
                            self.pages[&24200]["defense"][0]["hp"].clone();
                    } else {
                        let q = &mut self.pages.get_mut(&10400).unwrap()["quest_list"][0];
                        let n = q["progress"][0]["value"].as_u64().unwrap() + 1;
                        q["progress"][0]["value"] = json!(n);
                        q["finish"] = json!(u8::from(n == 3));
                    }
                    self.credit(3, fault);
                }
                let mut bytes = if combat == 16 {
                    frame(
                        24203,
                        native(
                            24203,
                            json!({"result":result,"item_rewards":[{"bid":3,"num":3}],"target_role_name":target}),
                        ),
                    )
                } else {
                    frame(
                        21309,
                        native(
                            21309,
                            json!({"bossid":1,"all_dps":100,"award_list":[{"bid":3,"num":3}],"target_role_name":target}),
                        ),
                    )
                };
                bytes.extend(frame(20006,native(20006,json!({"combat_type":combat,"result":result,"item_rewards":[{"bid":3,"num":3}],"target_role_name":target}))));
                bytes
            }
            _ => panic!("extra guild control {command}"),
        }
    }
}
#[derive(Default)]
struct GuildTrace {
    signatures: Vec<Value>,
    commands: Vec<u16>,
    writes: Vec<(u16, Value)>,
    partial: Vec<u16>,
    controls: Vec<u16>,
}
async fn guild_peer(
    peer: &mut TcpStream,
    world: &mut GuildWorld,
    fault: GuildFault,
    started: Instant,
    source: &Path,
) -> GuildTrace {
    let mut trace = GuildTrace::default();
    let mut signatures = vec![];
    let mut pending = None::<Value>;
    let mut repeated = 0u32;
    loop {
        let mut header = [0; 4];
        let received = fill(peer, &mut header).await;
        if received == 0 {
            break;
        }
        assert_eq!(received, 4);
        let size = u32::from_be_bytes(header) as usize;
        assert!((2..=1024 * 1024).contains(&size));
        let mut command = [0; 2];
        assert_eq!(fill(peer, &mut command).await, 2);
        let c = u16::from_be_bytes(command);
        let mut body = vec![0; size - 2];
        let received = fill(peer, &mut body).await;
        let complete = received == body.len();
        body.truncate(received);
        if c == 1197 {
            assert!(complete);
            assert_eq!(repeated, 0);
            assert!(pending.is_none());
            let codec = Codec::bundled().unwrap();
            let mut used = 0;
            let value =
                codec::decode_fields(&codec.schema.send["1197"], &body, &mut used, 0).unwrap();
            assert_eq!(used, body.len());
            signatures.push(value.clone());
            pending = Some(value);
            continue;
        }
        let signed = if repeated > 0 {
            assert_eq!(c, 21317);
            assert!(pending.is_none());
            repeated -= 1;
            false
        } else if needs_signature(c) {
            let signature = pending
                .take()
                .expect("one original signature before nonrepeated command");
            let index = signature["idx"].as_u64().unwrap() as u32;
            let time = signature["time"].as_u64().unwrap() as u32;
            assert_eq!(signature, signing_fields(c, index, time));
            if c == 21317 {
                repeated = world.frames - 1;
            }
            true
        } else {
            assert!(pending.is_none());
            false
        };
        let request = Request111 {
            command: c,
            body,
            complete,
            signature: signed,
        };

        let c = request.command;
        if !request.complete {
            trace.partial.push(c);
            break;
        }
        let values = decoded(&request);
        trace.commands.push(c);
        let mut bytes = if domain::MUTATIONS.contains(&c) {
            trace.writes.push((c, values.clone()));
            let bytes = world.begin(c, &values, fault);
            if fault == GuildFault::Source {
                equal_replace(&source.join("task_params.json"));
            }
            bytes
        } else if matches!(c, 20001 | 20019 | 20005) {
            trace.controls.push(c);
            world.control(c, fault)
        } else {
            match c {
                1199 => frame(
                    c,
                    json!({"time":world.now+started.elapsed().as_secs()as u32+if world.writes>0&&fault==GuildFault::Day{86400}else{0}}),
                ),
                10300 => {
                    let mut out = frame(
                        10301,
                        json!({"rid":if world.writes>0&&fault==GuildFault::ForeignRole{99}else{world.rid},"srv_id":"ns_300","name":"Fixture","lev":80}),
                    );
                    out.extend(frame(10302, world.wallet.clone()));
                    out
                }
                10500..=10503 => frame(c, json!({"volume":1000,"open_times":0,"item_list":[]})),
                11025 if world.groups.is_some() => world
                    .groups
                    .as_ref()
                    .unwrap()
                    .iter()
                    .flat_map(|group| frame(11025, group.clone()))
                    .collect(),
                c if domain::PAGES.contains(&c) => frame(c, world.pages[&c].clone()),
                _ => panic!("unknown guild query {c}"),
            }
        };
        if domain::MUTATIONS.contains(&c) && fault == GuildFault::Refund {
            let old = world.wallet["gold"].as_u64().unwrap();
            bytes.extend(frame(10305, json!({"assets":[{"label":3,"val":old-100}]})));
            bytes.extend(frame(10305, json!({"assets":[{"label":3,"val":old}]})));
        }
        if peer.write_all(&bytes).await.is_err() {
            break;
        }
    }
    for pair in signatures.windows(2){assert!(pair[0]["idx"].as_u64().unwrap()+1==pair[1]["idx"].as_u64().unwrap(),"continuous original actor signature index");assert!(pair[0]["time"].as_u64()<=pair[1]["time"].as_u64(),"native guarded signature time cannot regress after1199");}
    trace.signatures = signatures;
    trace
}
struct GuildRun {
    _seed: Option<tempfile::TempDir>,
    root: tempfile::TempDir,
    source: PathBuf,
    free: PathBuf,
    result: Result<crate::tasks::Batch, String>,
    trace: GuildTrace,
}
#[inline(never)]
fn guild_run(
    mut world: GuildWorld,
    options: Value,
    fault: GuildFault,
    shared: Option<(PathBuf, PathBuf)>,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = GuildRun>>> {
    Box::pin(async move {
        let task = world.task;
        let seed = if shared.is_none() {
            Some(tempfile::tempdir().unwrap())
        } else {
            None
        };
        let params = json!({"arena":options235(0),(task):options});
        let alias = if shared.is_some() {
            "guild-alias"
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
            let mut care = explicit_care(1000);
            care["spending"]["categories"]["guildboss"] = json!(1000);
            fs::write(
                source.join("unattended_settings.json"),
                serde_json::to_vec(&care).unwrap(),
            )
            .unwrap();
            fs::write(source.join("unattended.lock"), b"").unwrap();
            let free=seed.path().join("free-rewards-v1.sqlite3");
            if let Some(kind)=world.old_receipt{if kind=="paid"{let folder=source.join("guildboss_paid_receipts");fs::create_dir(&folder).unwrap();let name=crate::legacy_giftcode::role_digest(world.rid,"ns_300").unwrap();fs::write(folder.join(format!("{name}.json")),serde_json::to_vec(&json!({"schema":1,"role":[world.rid,"ns_300"],"pending":{"command":21312,"state":"attempted"}})).unwrap()).unwrap();}else{let id=crate::spending::identity("recruit71","gjx",world.rid,"ns_300").unwrap();let journal=crate::receipts::Journal::new(&free);journal.guildwar_box_clear(&id).unwrap();let db=Connection::open(&free).unwrap();db.execute("INSERT INTO guildwar_box_receipts VALUES ('old',?,'old-cycle','attempted',?,NULL,1,1,1)",rusqlite::params![id,serde_json::to_string(&json!({"cycle":"old-cycle","original":{"originalSettings":{"role":[world.rid,"ns_300"]}}})).unwrap()]).unwrap();}}
            Some((source, free))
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
        let _reset = crate::transport::guild_modes_native::GuildModesHookReset;
        if fault == GuildFault::Partial {
            crate::transport::guild_modes_native::partial_next();
        }
        if fault == GuildFault::Cancel {
            crate::transport::guild_modes_native::set_test_hook(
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
            if task == "guildrace" {
                let refused = service
                    .run_admitted_daily_tasks180(
                        vec![task.into()],
                        7,
                        rid,
                        "ns_300".into(),
                        execution.clone(),
                    )
                    .await;
                assert!(
                    refused.as_ref().is_err_and(|s| s.contains("手动")),
                    "{:?}",
                    refused
                );
            }
            let result = service
                .run_prepared_tasks(vec![task.into()], 7, rid, "ns_300".into(), execution)
                .await;
            service.disconnect().await;
            result
        };
        let (result, (), trace) = tokio::join!(
            Box::pin(caller),
            actor.unwrap().run(),
            Box::pin(guild_peer(
                &mut peer,
                &mut world,
                fault,
                native_started,
                &source
            ))
        );
        assert_eq!(http.completed().0, 0);
        if fault != GuildFault::Source {
            assert_eq!(fs::read(source.join("task_params.json")).unwrap(), original);
        }
        GuildRun {
            _seed: seed,
            root,
            source,
            free,
            result,
            trace,
        }
    })
}
fn guild_rows(run: &GuildRun) -> Vec<Value> {
    guild_rows_at(&run.source)
}
fn guild_rows_at(source: &Path) -> Vec<Value> {
    let path = source.join("diamond_spending.sqlite3");
    if !path.exists() {
        return vec![];
    }
    let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let exists: bool = db
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='guild_modes_attempts_v1')",
            [],
            |r| r.get(0),
        )
        .unwrap();
    if !exists {
        return vec![];
    }
    let mut q = db
        .prepare("SELECT record_json FROM guild_modes_attempts_v1 ORDER BY rowid")
        .unwrap();
    let rows = q
        .query_map([], |r| r.get::<_, String>(0))
        .unwrap()
        .map(|s| serde_json::from_str(&s.unwrap()).unwrap())
        .collect();
    rows
}

fn guild_options(task: &str) -> Value {
    if task == "guildrace" {
        json!({"frames":6,"wait_ms":3000,"allow_buy":true,"max_buy":1,"real_challenge":false,"dry_run":false,"opaque":{"off":false,"zero":0}})
    } else {
        json!({"claim_box":true,"fight":true,"difficulty":2,"max_fight":2,"wait_seconds":30,"dry_run":false,"opaque":{"off":false,"zero":0}})
    }
}

#[inline(never)]
fn guild_local_run<'a>(
    root: &'a Path,
    account: &'a str,
    mut world: GuildWorld,
    fault: GuildFault,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = (crate::free_rewards::ResultSummary, GuildTrace)> + 'a>> {
    Box::pin(async move {
        let source = root.join("legacy");
        let saved = [root.join("settings.protected"), root.join("accounts.protected")];
        let before = saved.each_ref().map(|path| fs::read(path).unwrap());
        let (authority, actor, mut peer, started) =
            Box::pin(local_play_context(root, account, world.now)).await;
        let (service, execution, http) = authority.arena315_into_service().await;
        http.repeat_first_pending_for_fixture(1);
        let task = world.task;
        let caller = async {
            if task == "guildrace" {
                let denied = service.run_admitted_daily_tasks180(
                    vec![task.into()], 7, 7, "ns_300".into(), execution.clone(),
                ).await;
                assert!(denied.is_err_and(|error| error.contains("手动")));
            }
            let result = service.run_prepared_tasks(vec![task.into()], 7, 7, "ns_300".into(), execution).await;
            service.disconnect().await;
            let mut batch = result.unwrap();
            assert_eq!(batch.results.len(), 1);
            batch.results.remove(0)
        };
        let (result, (), trace) = tokio::join!(
            Box::pin(caller),
            Box::pin(actor.run()),
            Box::pin(guild_peer(&mut peer, &mut world, fault, started, &source))
        );
        assert_eq!(http.completed().0, 0);
        assert_eq!(saved.each_ref().map(|path| fs::read(path).unwrap()), before);
        assert!(!source.join("task_params.json").exists());
        assert!(!source.join("unattended_settings.json").exists());
        (result, trace)
    })
}

#[tokio::test]
async fn guild_modes_local_workspace_war_confirms_box_and_saved_challenge() {
    let root = local_play_workspace("guildwar", json!({"claim_box":true,"fight":true,"difficulty":2,"max_fight":1,"dry_run":false}));
    let (row, trace) =
        guild_local_run(root.path(), LOCAL_PLAY_ACCOUNTS[0], GuildWorld::new("guildwar"), GuildFault::None).await;
    assert_eq!((row.kind, row.done), (Kind::Completed, 2), "{}", row.detail);
    assert_eq!(trace.writes.iter().map(|(command, _)| *command).collect::<Vec<_>>(), [24221, 24202]);
    assert_eq!(trace.controls, [20001, 20019, 20005]);
    let rows = guild_rows_at(&root.path().join("legacy"));
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().all(|row| row["state"] == "complete"));
    assert_eq!(rows[1]["known"]["facts"]["result"], 1);
}

#[tokio::test]
async fn guild_modes_local_workspace_war_unknown_blocks_next_day_alias() {
    let root = local_play_workspace("guildwar", json!({"claim_box":true,"fight":false,"dry_run":false}));
    let source = root.path().join("legacy");
    let (row, trace) =
        guild_local_run(root.path(), LOCAL_PLAY_ACCOUNTS[0], GuildWorld::new("guildwar"), GuildFault::MissingAck).await;
    assert_eq!(row.kind, Kind::Pending, "{}", row.detail);
    assert_eq!(trace.writes.iter().map(|(command, _)| *command).collect::<Vec<_>>(), [24221]);
    let original = guild_rows_at(&source);
    assert_eq!(original.len(), 1);
    assert_eq!(original[0]["state"], "wire_entered");
    let mut next_day = GuildWorld::new("guildwar");
    next_day.now += 86400;
    let (row, trace) =
        guild_local_run(root.path(), LOCAL_PLAY_ACCOUNTS[1], next_day, GuildFault::None).await;
    assert_eq!(row.kind, Kind::Pending, "{}", row.detail);
    assert!(trace.writes.is_empty());
    assert_eq!(guild_rows_at(&source), original);
}

#[tokio::test]
async fn guild_modes_local_workspace_does_not_enter_legacy_race_path() {
    let root = local_play_workspace("guildrace", json!({}));
    let (row, trace) =
        guild_local_run(root.path(), LOCAL_PLAY_ACCOUNTS[0], GuildWorld::new("guildrace"), GuildFault::None).await;
    assert_eq!(row.kind, Kind::Failed);
    assert!(row.detail.contains("公会 Boss"), "{}", row.detail);
    assert!(trace.writes.is_empty());
    assert!(!root.path().join("legacy/diamond_spending.sqlite3").exists());
}

#[tokio::test]
async fn guild_modes_race_two_original_six_frame_bursts_one_signature_each_confirm_all_rewards() {
    let run = guild_run(
        GuildWorld::new("guildrace"),
        guild_options("guildrace"),
        GuildFault::None,
        None,
    )
    .await;
    let rows = guild_rows(&run);
    let burst_signatures = run
        .trace
        .signatures
        .iter()
        .filter(|signature| {
            let i = signature["idx"].as_u64().unwrap() as u32;
            let t = signature["time"].as_u64().unwrap() as u32;
            **signature == signing_fields(21317, i, t)
        })
        .count();
    assert_eq!(
        burst_signatures, 2,
        "one signature per each original six-frame burst"
    );
    assert!(run.result.is_ok(), "{:?}", run.result);
    assert_eq!(rows.len(), 2, "{:?}", rows);
    assert_eq!(run.trace.writes.len(), 12);
    for row in rows {
        assert_eq!(row["state"], "complete");
        assert_eq!(row["before"]["plan"]["quote"]["frames"], 6);
        assert_eq!(row["known"]["facts"]["settlementHits"], 6);
        assert_eq!(row["known"]["facts"]["diamondIncome"], 6);
        let bytes = serde_json::from_value::<Vec<u8>>(row["wire"]["wire"].clone()).unwrap();
        let body = serde_json::from_value::<Vec<u8>>(row["wire"]["body"].clone()).unwrap();
        domain::validate_repeat_count(&bytes, &body, 6).unwrap();
        domain::outbound(Codec::bundled().unwrap(), 21317, &bytes, &body).unwrap();
    }
}
#[tokio::test]
async fn guild_modes_original_red_first_buy_once_then_exactly_one_burst() {
    let mut world = GuildWorld::new("guildrace");
    world.pages.get_mut(&21300).unwrap()["count"] = json!(0);
    let run = guild_run(world, guild_options("guildrace"), GuildFault::None, None).await;
    let rows = guild_rows(&run);
    assert_eq!(rows.len(), 2, "{:?}", rows);
    assert_eq!(
        run.trace.writes.iter().filter(|(c, _)| *c == 21312).count(),
        1
    );
    assert_eq!(
        run.trace.writes.iter().filter(|(c, _)| *c == 21317).count(),
        6
    );
    assert_eq!(
        rows[0]["known"]["facts"]["grossDebits"],
        json!({"3":10,"4":10})
    );
    assert_eq!(rows[0]["known"]["facts"]["diamondSpent"], 10);
    assert!(rows.iter().all(|r| r["state"] == "complete"));
}
#[tokio::test]
async fn guild_modes_war_original_box_then_two_played_battles_independent_state_and_resources() {
    let run = guild_run(
        GuildWorld::new("guildwar"),
        guild_options("guildwar"),
        GuildFault::None,
        None,
    )
    .await;
    let rows = guild_rows(&run);
    assert_eq!(rows.len(), 3, "{:?}", rows);
    assert!(rows.iter().all(|r| r["state"] == "complete"));
    assert_eq!(
        run.trace.writes.iter().map(|(c, _)| *c).collect::<Vec<_>>(),
        vec![24221, 24202, 24202]
    );
    assert_eq!(
        run.trace.controls,
        vec![20001, 20019, 20005, 20001, 20019, 20005]
    );
    assert!(!run
        .trace
        .commands
        .iter()
        .any(|c| matches!(c, 20022 | 20062 | 20060)));
    for row in rows.iter().skip(1) {
        assert_eq!(row["known"]["facts"]["result"], 1);
        assert_eq!(row["controls"].as_array().unwrap().len(), 3);
    }
}
#[tokio::test]
async fn guild_modes_war_lost_fight_stops_before_second_original_attempt() {
    let run = guild_run(
        GuildWorld::new("guildwar"),
        guild_options("guildwar"),
        GuildFault::Loss,
        None,
    )
    .await;
    let rows = guild_rows(&run);
    assert_eq!(rows.len(), 2, "{:?}", rows);
    assert_eq!(rows[1]["state"], "complete");
    assert_eq!(rows[1]["known"]["facts"]["result"], 0);
    assert_eq!(
        run.trace.writes.iter().filter(|(c, _)| *c == 24202).count(),
        1
    );
}
#[tokio::test]
async fn guild_modes_original_disabled_dry_closed_and_caps_do_not_send_extra_writes() {
    for task in ["guildrace", "guildwar"] {
        let mut options = guild_options(task);
        options["dry_run"] = json!(true);
        let run = guild_run(GuildWorld::new(task), options, GuildFault::None, None).await;
        assert!(run.trace.writes.is_empty());
        assert!(guild_rows(&run).is_empty());
    }
    for options in [
        json!({"claim_box":false,"fight":false}),
        json!({"claim_box":false,"fight":true,"max_fight":0}),
    ] {
        let run = guild_run(GuildWorld::new("guildwar"), options, GuildFault::None, None).await;
        assert!(run.trace.writes.is_empty());
    }
    let mut world = GuildWorld::new("guildwar");
    world.pages.get_mut(&24204).unwrap()["status"] = json!(3);
    let mut options = guild_options("guildwar");
    options["claim_box"] = json!(false);
    let run = guild_run(world, options, GuildFault::None, None).await;
    assert!(run.trace.writes.is_empty());
    let mut world = GuildWorld::new("guildrace");
    world.pages.get_mut(&21300).unwrap()["count"] = json!(0);
    world.wallet["gold"] = json!(0);
    world.wallet["red_gold"] = json!(0);
    let run = guild_run(world, guild_options("guildrace"), GuildFault::None, None).await;
    assert!(run.trace.writes.is_empty());
}
#[tokio::test]
async fn guild_modes_original_ack_state_credit_source_role_day_and_refund_faults_keep_unknown() {
    for fault in [
        GuildFault::AckOnly,
        GuildFault::NoResource,
        GuildFault::WrongAck,
        GuildFault::Refund,
        GuildFault::ForeignRole,
        GuildFault::Day,
        GuildFault::Source,
        GuildFault::DuplicateAck,
    ] {
        let mut options = guild_options("guildwar");
        options["fight"] = json!(false);
        let run = guild_run(GuildWorld::new("guildwar"), options, fault, None).await;
        let rows = guild_rows(&run);
        assert_eq!(rows.len(), 1, "fault {fault:?}: {rows:?}");
        assert_ne!(rows[0]["state"], "complete", "fault {fault:?}");
        assert_eq!(run.trace.writes.len(), 1, "fault {fault:?}");
    }
}
#[tokio::test]
async fn guild_modes_original_partial_and_cancel_no_second_attempt() {
    for fault in [GuildFault::Partial, GuildFault::Cancel] {
        let run = guild_run(
            GuildWorld::new("guildwar"),
            guild_options("guildwar"),
            fault,
            None,
        )
        .await;
        let rows = guild_rows(&run);
        assert_eq!(rows.len(), 1, "{:?}", rows);
        assert_ne!(rows[0]["state"], "complete");
        if fault == GuildFault::Cancel {
            assert!(run.trace.writes.is_empty());
            assert_eq!(rows[0]["state"], "not_sent");
        } else {
            assert_eq!(run.trace.partial, vec![24221]);
        }
    }
}
#[tokio::test]
async fn guild_modes_hidden_real_challenge_uses_one_original_strongest_partner_type9_and_quest() {
    let mut options = guild_options("guildrace");
    options["real_challenge"] = json!(true);
    let run = guild_run(
        GuildWorld::new("guildrace"),
        options,
        GuildFault::None,
        None,
    )
    .await;
    let rows = guild_rows(&run);
    assert!(rows.iter().all(|r| r["state"] == "complete"), "{:?}", rows);
    assert_eq!(
        run.trace.writes.iter().filter(|(c, _)| *c == 21308).count(),
        3
    );
    for (_, v) in run.trace.writes.iter().filter(|(c, _)| *c == 21308) {
        assert_eq!(
            *v,
            json!({"boss_id":1,"formation_type":1,"pos_info":[{"pos":1,"id":11}],"hallows_id":0})
        );
    }
}
#[tokio::test]
async fn guild_modes_unknown_restart_alias_and_new_day_never_resends_other_role_can_run() {
    let mut options = guild_options("guildwar");
    options["fight"] = json!(false);
    let first = guild_run(
        GuildWorld::new("guildwar"),
        options.clone(),
        GuildFault::MissingAck,
        None,
    )
    .await;
    let old = guild_rows(&first);
    assert_eq!(old.len(), 1);
    let shared = Some((first.source.clone(), first.free.clone()));
    let mut world = GuildWorld::new("guildwar");
    world.now += 86400;
    let again = guild_run(world, options.clone(), GuildFault::None, shared.clone()).await;
    assert!(again.trace.writes.is_empty());
    assert_eq!(guild_rows(&again), old);
    let mut other = GuildWorld::new("guildwar");
    other.rid = 8;
    let run = guild_run(other, options, GuildFault::None, shared).await;
    assert_eq!(run.trace.writes.len(), 1);
    let rows = guild_rows(&run);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[1]["state"], "complete");
    assert_eq!(rows[0], old[0]);
}

#[tokio::test]
async fn guild_modes_explicit_reject_requires_unchanged_full_state_and_resources_and_releases_only_own_attempt(
) {
    let mut options = guild_options("guildwar");
    options["fight"] = json!(false);
    let first = guild_run(
        GuildWorld::new("guildwar"),
        options.clone(),
        GuildFault::Rejected,
        None,
    )
    .await;
    let rows = guild_rows(&first);
    assert_eq!(rows.len(), 1, "{:?}", rows);
    assert_eq!(rows[0]["state"], "rejected");
    assert_eq!(rows[0]["known"]["facts"]["rejected"], true);
    assert_eq!(first.trace.writes.len(), 1);
    let second = guild_run(
        GuildWorld::new("guildwar"),
        options,
        GuildFault::None,
        Some((first.source.clone(), first.free.clone())),
    )
    .await;
    let rows = guild_rows(&second);
    assert_eq!(rows.len(), 2, "{:?}", rows);
    assert_eq!(rows[0]["state"], "rejected");
    assert_eq!(rows[1]["state"], "complete");
    assert_eq!(second.trace.writes.len(), 1);
}

#[tokio::test]
async fn guild_modes_hidden_real_challenge_merges_all_native11025_groups_num100_and_same_id_power_updates(
) {
    for malformed in [false, true] {
        let mut world = GuildWorld::new("guildrace");
        let group = |rows: Value| {
            native(
                11025,
                json!({"sort_type":1,"num":100,"buy_num":0,"partners":rows}),
            )
        };
        world.groups = Some(if malformed {
            vec![group(
                json!([{"partner_id":11,"bid":10001,"power":900},{"partner_id":11,"bid":10001,"power":1000}]),
            )]
        } else {
            vec![
                group(json!([{"partner_id":11,"bid":10001,"power":900}])),
                group(json!([{"partner_id":12,"bid":10002,"power":100}])),
                group(json!([{"partner_id":12,"bid":10002,"power":1000}])),
            ]
        });
        let mut options = guild_options("guildrace");
        options["real_challenge"] = json!(true);
        let run = guild_run(world, options, GuildFault::None, None).await;
        let rows = guild_rows(&run);
        if malformed {
            assert!(run.trace.writes.is_empty());
            assert!(rows.is_empty());
        } else {
            assert!(rows.iter().all(|r| r["state"] == "complete"), "{:?}", rows);
            let writes = run
                .trace
                .writes
                .iter()
                .filter(|(c, _)| *c == 21308)
                .collect::<Vec<_>>();
            assert_eq!(writes.len(), 3);
            assert!(writes
                .iter()
                .all(|(_, v)| v["pos_info"] == json!([{"pos":1,"id":12}])));
            let merged = &rows[0]["before"]["snapshot"]["pages"]["11025"];
            assert_eq!(merged["num"], 100);
            assert_eq!(merged["partners"].as_array().unwrap().len(), 2);
            assert_eq!(merged["partners"][0]["partner_id"], 11);
            assert_eq!(merged["partners"][1]["power"], 1000);
        }
    }
}
#[tokio::test]
async fn guild_modes_original_box_assigns_reward_after_claim_and_other_members_claims_do_not_invalidate_own_credit(
) {
    let mut world = GuildWorld::new("guildwar");
    world.variable_box = true;
    world.pages.get_mut(&24220).unwrap()["guild_war_box"] = json!([{"order":1,"rid":0,"sid":"","name":"","item_id":0,"item_num":0},{"order":2,"rid":0,"sid":"","name":"","item_id":0,"item_num":0}]);
    let mut options = guild_options("guildwar");
    options["fight"] = json!(false);
    let run = guild_run(world, options, GuildFault::None, None).await;
    let rows = guild_rows(&run);
    assert_eq!(rows.len(), 1, "{:?}", rows);
    assert_eq!(rows[0]["state"], "complete");
    assert_eq!(rows[0]["known"]["facts"]["rewards"], json!({"3":5}));
    assert_eq!(run.trace.writes.len(), 1);
}

#[tokio::test]
async fn guild_modes_original_claims_available_box_before_refusing_preexisting_battle() {
    let mut world = GuildWorld::new("guildwar");
    world.pages.get_mut(&20030).unwrap()["is_in_combat"] = json!(1);
    let run = guild_run(world, guild_options("guildwar"), GuildFault::None, None).await;
    let rows = guild_rows(&run);
    assert_eq!(rows.len(), 1, "{:?}", rows);
    assert_eq!(rows[0]["state"], "complete");
    assert_eq!(
        run.trace.writes.iter().map(|(c, _)| *c).collect::<Vec<_>>(),
        vec![24221]
    );
    assert!(run.trace.controls.is_empty());
}

#[tokio::test]
async fn guild_modes_reuses_original_paid_file_and_old_war_sql_fences_without_reset_or_replay() {
    for task in ["guildrace", "guildwar"] {
        for old in ["paid", "war"] {
            let mut world = GuildWorld::new(task);
            world.old_receipt = Some(old);
            let run = guild_run(world, guild_options(task), GuildFault::None, None).await;
            assert!(run.trace.writes.is_empty(), "{task}/{old}");
            assert!(guild_rows(&run).is_empty());
            if old == "paid" {
                let role = crate::legacy_giftcode::role_digest(7, "ns_300").unwrap();
                let value: Value = serde_json::from_slice(
                    &fs::read(
                        run.source
                            .join("guildboss_paid_receipts")
                            .join(format!("{role}.json")),
                    )
                    .unwrap(),
                )
                .unwrap();
                assert_eq!(
                    value["pending"],
                    json!({"command":21312,"state":"attempted"})
                );
            } else {
                let db = Connection::open_with_flags(&run.free, OpenFlags::SQLITE_OPEN_READ_ONLY)
                    .unwrap();
                let row: (String, String) = db
                    .query_row(
                        "SELECT state,cycle FROM guildwar_box_receipts WHERE id='old'",
                        [],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )
                    .unwrap();
                assert_eq!(row, ("attempted".into(), "old-cycle".into()));
            }
        }
    }
}

#[path="pvp_war_native_tests.rs"]mod pvp_complete_native;
