//! Full original saved Service/TCP/SQLite paths, no game server.
use super::*;
use crate::gemrealm as gem;
use std::collections::BTreeMap;
#[path = "exploration_caretaker_proof_fixture.rs"]
mod care_fixture;
fn frame(c: u16, v: Value) -> Vec<u8> {
    let codec = Codec::bundled().unwrap();
    let v = native(c, v);
    let b = crate::codec::encode_fields(&codec.schema.recv[&c.to_string()], &v, 0).unwrap();
    assert_eq!(codec.decode(c, &b).unwrap().data, v);
    crate::codec::frame(c, &b).unwrap()
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum GemFault {
    None,
    NoAck,
    NoResult,
    WrongCount,
    WrongCredit,
    WrongTarget,
    GoldDip,
    ForeignRole,
    Day,
    Source,
    Partial,
    Busy,
    Resume,
    ForeignResume,
    Loss,
    ChangedTarget,
    CareStop,
    ClaimProjectionDenied,
    BorrowForeground,
}
struct GemWorld {
    rid: u32,
    vip: u16,
    now: u32,
    state: Value,
    form: Value,
    roster: Value,
    holes: BTreeMap<(u32, u32), Value>,
    wallet_base: Value,
    gold: u32,
    coin: u32,
    logs: Vec<Value>,
    used: bool,
    busy: bool,
    resume: bool,
    target: (u32, u32),
    rob_type: u32,
}
impl GemWorld {
    fn new() -> Self {
        let mut holes = BTreeMap::new();
        for page in 1..=5 {
            holes.insert((page,1),json!({"page_id":page,"hole_id":1,"rid":0,"name":"","power":0,"left_time":0,"occupy_begin_time":0,"income":[]}));
            holes.insert((page,2),json!({"page_id":page,"hole_id":2,"rid":8+page,"name":format!("Target{page}"),"power":10,"left_time":3600,"occupy_begin_time":NOW-3600,"income":[{"item_id":42,"num":100}]}));
        }
        Self {
            rid: 7,
            vip: 5,
            now: NOW,
            state: json!({"rob_cnt":0,"rob_free_cnt":1,"rob_buy_cnt":0,"occupy_page_id":0,"occupy_hole_id":0,"occupy_time":0,"end_time":NOW+86400,"multi_val":1,"privilege":0}),
            form: json!({"type":30,"formation_type":11,"pos_info":[{"pos":1,"id":1}],"hallows_id":0}),
            roster: json!({"partners":(1..=6).map(|id|json!({"partner_id":id,"bid":10000+id,"power":100-id,"star":10,"lev":80})).collect::<Vec<_>>()}),
            holes,
            wallet_base: native(10302, json!({"lev":80,"coin":20000,"red_gold":100,"energy":100,"energy_max":50000})),
            gold: 10000,
            coin: 0,
            logs: vec![],
            used: false,
            busy: false,
            resume: false,
            target: (1, 1),
            rob_type: 2,
        }
    }
    fn init(&self, c: u16, fault: GemFault) -> Vec<u8> {
        let t = &self.holes[&self.target];
        let mut v = json!({"combat_type":30,"actor_role_name":"Fixture","target_role_name":t["name"],"objects":[{"group":1,"owner_id":if fault==GemFault::ForeignResume{99}else{self.rid},"owner_srv_id":"ns_300"},{"group":2,"owner_id":t["rid"],"owner_srv_id":"ns_301"}]});
        if c == 20013 {
            v["action_count"] = json!(0);
        }
        frame(c, v)
    }
    fn wallet(&self) -> Value {
        let mut wallet = self.wallet_base.clone();
        wallet["gold"] = json!(self.gold);
        wallet["secret_coin"] = json!(self.coin);
        wallet
    }
    fn complete(&mut self, fault: GemFault) -> Vec<u8> {
        let target = self.holes[&self.target].clone();
        self.busy = false;
        if fault != GemFault::WrongCount && !self.resume {
            if self.state["rob_free_cnt"].as_u64().unwrap() > 0 {
                self.state["rob_free_cnt"] =
                    json!(self.state["rob_free_cnt"].as_u64().unwrap() - 1);
            } else {
                self.state["rob_cnt"] = json!(self.state["rob_cnt"].as_u64().unwrap() - 1);
            }
        }
        self.resume = false;
        let win = fault != GemFault::Loss;
        let reward = if !win {
            0
        } else if self.rob_type == 2 {
            let (percent, bonus) = match self.target.1 {
                1 => (40, 100),
                2..=4 => (20, 50),
                _ => (10, 20),
            };
            let income = target["income"].as_array().unwrap().iter()
                .find(|item| item["item_id"] == 42)
                .and_then(|item| item["num"].as_u64()).unwrap_or(0) as u32;
            bonus + income * percent / 100
        } else {
            20
        };
        if win && fault != GemFault::WrongCredit {
            self.coin += reward;
        }
        if win && self.rob_type == 2 {
            self.state["occupy_page_id"] = json!(self.target.0);
            self.state["occupy_hole_id"] = json!(self.target.1);
            self.state["occupy_time"] = json!(self.now);
            let t = self.holes.get_mut(&self.target).unwrap();
            t["rid"] = json!(if fault == GemFault::WrongTarget {
                99
            } else {
                self.rid
            });
            t["name"] = json!("Fixture");
            t["left_time"] = json!(28800);
            t["occupy_begin_time"] = json!(self.now);
        } else if win {
            self.logs.push(json!({"name":target["name"],"type":1,"ret":1,"replay_id":500,"time":self.now,"loss":[{"item_id":42,"num":reward}]}));
        }
        frame(
            20006,
            json!({"combat_type":30,"result":if win{1}else{2},"target_role_name":target["name"],"item_rewards":if reward>0{vec![json!({"bid":42,"num":reward})]}else{vec![]}}),
        )
    }
}
#[derive(Default)]
struct GemTrace {
    commands: Vec<(u16, Value)>,
    writes: Vec<(u16, Value)>,
    controls: Vec<u16>,
    partial: Vec<u16>,
}
async fn gem_peer(
    peer: &mut TcpStream,
    w: &mut GemWorld,
    fault: GemFault,
    started: Instant,
    source: &Path,
) -> GemTrace {
    gem_peer_until(peer, w, fault, started, source, false).await
}

async fn gem_peer_until(
    peer: &mut TcpStream,
    w: &mut GemWorld,
    fault: GemFault,
    started: Instant,
    source: &Path,
    handoff_after_occupation: bool,
) -> GemTrace {
    let mut trace = GemTrace::default();
    loop {
        let mut h = [0; 4];
        if tokio::time::timeout(Duration::from_secs(90), peer.read_exact(&mut h))
            .await
            .unwrap()
            .is_err()
        {
            break;
        }
        let len = u32::from_be_bytes(h) as usize;
        let mut bytes = vec![0; len];
        let mut got = 0;
        while got < len {
            match peer.read(&mut bytes[got..]).await {
                Ok(0) | Err(_) => break,
                Ok(n) => got += n,
            }
        }
        if got < 2 {
            break;
        }
        let c = u16::from_be_bytes(bytes[..2].try_into().unwrap());
        if c == 1197 {
            assert_eq!(got, len);
            continue;
        }
        if got < len {
            trace.partial.push(c);
            break;
        }
        let v = decoded(&Request111 {
            command: c,
            body: bytes[2..].to_vec(),
            complete: true,
            signature: needs_signature(c),
        });
        trace.commands.push((c, v.clone()));
        let mut reply = vec![];
        if [30701, 30702, 30703, 11212].contains(&c) {
            trace.writes.push((c, v.clone()));
            w.used = true;
            if fault == GemFault::NoAck {
                continue;
            }
            if fault == GemFault::Source {
                equal_replace(&source.join("task_params.json"));
            }
            match c {
                30701 => {
                    w.gold -= 200;
                    w.state["rob_cnt"] = json!(w.state["rob_cnt"].as_u64().unwrap() + 1);
                    w.state["rob_buy_cnt"] = json!(w.state["rob_buy_cnt"].as_u64().unwrap() + 1);
                    reply.extend(frame(c,json!({"code":1,"rob_cnt":w.state["rob_cnt"],"buy_rob_cnt":w.state["rob_buy_cnt"]})));
                }
                11212 => {
                    w.form = v.clone();
                    reply.extend(frame(c, json!({"code":1,"type":30})));
                }
                30702 => {
                    w.state["occupy_page_id"] = json!(0);
                    w.state["occupy_hole_id"] = json!(0);
                    w.state["occupy_time"] = json!(0);
                    reply.extend(frame(c, json!({"code":1})));
                }
                30703 => {
                    w.target = (
                        v["page_id"].as_u64().unwrap() as u32,
                        v["hole_id"].as_u64().unwrap() as u32,
                    );
                    w.rob_type = v["rob_type"].as_u64().unwrap() as u32;
                    w.busy = true;
                    reply.extend(frame(c, json!({"code":1})));
                    if fault != GemFault::NoResult {
                        reply.extend(w.init(20027, fault));
                    }
                }
                _ => {}
            }
            if fault == GemFault::GoldDip {
                reply.extend(frame(10305, json!({"assets":[{"label":3,"val":w.gold-1}]})));
                reply.extend(frame(10305, json!({"assets":[{"label":3,"val":w.gold}]})));
            }
        } else if [20001, 20028, 20062].contains(&c) {
            trace.controls.push(c);
            reply.extend(frame(c, json!({"code":1})));
            if c == 20062 {
                reply.extend(w.complete(fault));
            } else {
                reply.extend(frame(20002, json!({"combat_type":30,"action_count":1})));
            }
        } else {
            reply = match c {
                1199 => frame(
                    c,
                    json!({"time":w.now+started.elapsed().as_secs()as u32+if w.used&&fault==GemFault::Day{86400}else{0}}),
                ),
                10300 => {
                    let mut b = frame(
                        10301,
                        json!({"rid":if w.used&&fault==GemFault::ForeignRole{99}else{w.rid},"srv_id":"ns_300","name":"Fixture","lev":w.wallet_base["lev"],"power":1000,"vip_lev":w.vip}),
                    );
                    b.extend(frame(10302, w.wallet()));
                    b
                }
                10500..=10503 => frame(c, json!({"volume":1000,"open_times":0,"item_list":[]})),
                30704 => frame(c, w.state.clone()),
                11211 => frame(c, w.form.clone()),
                11025 => frame(c, w.roster.clone()),
                30705 => frame(c, json!({"log_list":w.logs})),
                20030 => frame(
                    c,
                    json!({"is_in_combat":u8::from(w.busy||fault==GemFault::Busy)}),
                ),
                20060 => {
                    let mut b = frame(c, json!({"combat_type":30,"type":u8::from(w.resume)}));
                    if w.resume {
                        b.extend(w.init(20013, fault));
                    }
                    b
                }
                30700 => {
                    let page = v["page_id"].as_u64().unwrap() as u32;
                    frame(
                        c,
                        json!({"page_id":page,"hole_List":w.holes.iter().filter(|((p,_),_)|*p==page).map(|(_,r)|r).collect::<Vec<_>>()}),
                    )
                }
                30706 => {
                    let key = (
                        v["page_id"].as_u64().unwrap() as u32,
                        v["hole_id"].as_u64().unwrap() as u32,
                    );
                    let mut value = w.holes[&key].clone();
                    if fault == GemFault::ChangedTarget
                        && trace.commands.iter().filter(|(c, _)| *c == 30706).count() > 10
                    {
                        value["name"] = json!("Changed");
                    }
                    frame(c, value)
                }
                _ => panic!("unexpected gem request {c}"),
            };
        }
        if peer.write_all(&reply).await.is_err() {
            break;
        }
        if handoff_after_occupation
            && w.state["occupy_page_id"] == 1
            && trace.commands.iter().rev().take(3).map(|(command, _)| *command)
                .eq([1199, 30704, 30706])
        {
            break;
        }
    }
    trace
}

pub(in crate::transport) async fn lobby_gemrealm_peer(
    peer: &mut TcpStream, started: Instant, source: &Path, rid: u32, now: u32, wallet: Value,
) -> Value {
    let mut world = GemWorld::new();
    world.rid = rid;
    world.now = now;
    let gold = wallet["gold"].as_u64().unwrap();
    let coin = wallet["coin"].as_u64().unwrap();
    let secret_coin = wallet["secret_coin"].as_u64().unwrap();
    world.gold = u32::try_from(wallet["gold"].as_u64().unwrap()).unwrap();
    world.coin = u32::try_from(secret_coin).unwrap();
    world.wallet_base = wallet;
    let trace = gem_peer_until(peer, &mut world, GemFault::None, started, source, true).await;
    assert_eq!(trace.writes, [(30703, json!({"page_id":1,"hole_id":1,"rob_type":2}))]);
    assert_eq!(trace.controls, [20001, 20062]);
    let wallet = world.wallet();
    assert_eq!(wallet["gold"], gold);
    assert_eq!(wallet["coin"], coin);
    assert_eq!(wallet["secret_coin"], secret_coin + 100);
    wallet
}
struct GemRun {
    result: Result<crate::free_rewards::ResultSummary, String>,
    trace: GemTrace,
    _seed: Option<tempfile::TempDir>,
    root: tempfile::TempDir,
    source: PathBuf,
    path: PathBuf,
    free: PathBuf,
    care_state: Option<Value>,
}
fn options() -> Value {
    json!({"dry_run":false,"do_occupy":true,"do_rob":false,"max_act":1,"scan_max":80,"list_players":false,"opaque":{"null":null,"false":false,"zero":0}})
}
#[inline(never)]
fn gem_run(
    w: GemWorld,
    o: Value,
    fault: GemFault,
    shared: Option<(PathBuf, PathBuf)>,
    caretaker: bool,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = GemRun>>> {
    gem_run_with_shortcut(w, o, fault, shared, caretaker, None)
}
#[inline(never)]
fn gem_run_with_shortcut(
    w: GemWorld,
    o: Value,
    fault: GemFault,
    shared: Option<(PathBuf, PathBuf)>,
    caretaker: bool,
    shortcut: Option<crate::tasks::GemShortcut>,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = GemRun>>> {
    gem_run_with_invocation(w, o, fault, shared, caretaker, shortcut, None)
}
#[inline(never)]
fn gem_run_with_invocation(
    mut w: GemWorld,
    o: Value,
    fault: GemFault,
    shared: Option<(PathBuf, PathBuf)>,
    caretaker: bool,
    shortcut: Option<crate::tasks::GemShortcut>,
    auto: Option<crate::AutoGemOccupation>,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = GemRun>>> {
    Box::pin(async move {
        if matches!(fault, GemFault::Resume | GemFault::ForeignResume) {
            w.resume = true;
            w.busy = true;
        }
        let seed = if shared.is_none() {
            Some(tempfile::tempdir().unwrap())
        } else {
            None
        };
        let (source_path, free) = shared.unwrap_or_else(|| {
            let root = seed.as_ref().unwrap();
            (
                root.path().join("legacy"),
                root.path().join("free-rewards-v1.sqlite3"),
            )
        });
        if !source_path.exists() {
            fs::create_dir(&source_path).unwrap();
            fs::write(
                source_path.join("task_params.json"),
                serde_json::to_vec(&json!({"arena":options235(0),"gemrealm":o})).unwrap(),
            )
            .unwrap();
            let mut care = explicit_care(1000);
            care["spending"]["categories"]["other"] = json!(1000);
            for kind in ["daily", "goldtouch", "exploration"] {
                care[kind]["enabled"] = json!(false);
            }
            care["dispatch"]["enabled"] = json!(false);
            care["dispatch"]["idle_enabled"] = json!(false);
            care["gem"]["enabled"] = json!(caretaker);
            care["gem"]["optimize_team"] = json!(false);
            fs::write(
                source_path.join("unattended_settings.json"),
                serde_json::to_vec(&care).unwrap(),
            )
            .unwrap();
            fs::write(source_path.join("all_roles.json"),serde_json::to_vec(&json!({"all":{"roles":[{"rid":7,"srv":"ns_300","name":"Fixture"},{"rid":9,"srv":"ns_300","name":"Other"}]}})).unwrap()).unwrap();
            fs::write(source_path.join("accounts_saved.json"), b"[]").unwrap();
            fs::write(source_path.join("unattended.lock"), b"").unwrap();
        }
        let f = fixture_as(
            json!({}),
            w.rid,
            w.now,
            Some((source_path, free.clone())),
            if seed.is_some() {
                "recruit71"
            } else {
                "gem-alias"
            },
        )
        .await;
        let original = fs::read(f.source.join("task_params.json")).unwrap();
        let protected = fs::read(f.root.path().join("settings.protected")).unwrap();
        let Fixture {
            root,
            source,
            accounts,
            settings,
            authority,
            actor,
            peer,
            native_started,
        } = f;
        let (service, mut execution, http) = authority.arena315_into_service().await;
        let prepared = shortcut.is_some() || auto.is_some();
        if let Some(shortcut) = shortcut {
            execution = execution.for_gem_shortcut(shortcut).unwrap();
            http.repeat_first_pending_for_fixture(1);
        }
        if let Some(auto) = auto {
            execution = execution.for_gem_auto_occupy(auto).unwrap();
            http.repeat_first_pending_for_fixture(1);
        }
        let mut bound = if caretaker {
            Some(care_fixture::Bound::new(
                root.path(),
                &accounts,
                &settings,
                execution.clone(),
                "gem",
                i64::from(w.now),
            ))
        } else {
            None
        };
        if let Some(b) = &mut bound {
            service
                .recruit180_connected_selected_fixture(b.selected.take().unwrap())
                .await
                .unwrap();
            execution = b.admission.take().unwrap();
        }
        if fault == GemFault::CareStop {
            let store = bound.as_ref().unwrap().store.clone();
            crate::transport::gemrealm_native::set_hook(
                "socket-before-lock",
                Box::new(move |_| {
                    let snapshot = store.snapshot().unwrap();
                    store
                        .set_enabled(snapshot.revision.as_deref(), false)
                        .unwrap();
                }),
            );
        }
        if fault == GemFault::ClaimProjectionDenied {
            fs::write(source.join("gem_claims.json.publication-pending.json"), b"{}").unwrap();
        }
        let mut peer = peer.unwrap();
        let rid = w.rid;
        let _reset = crate::transport::gemrealm_native::HookReset;
        if fault == GemFault::Partial {
            crate::transport::gemrealm_native::partial_next(30703);
        }
        let caller = async {
            let args = (vec!["gemrealm".into()], 7, rid, "ns_300".into());
            let batch = if fault == GemFault::BorrowForeground {
                let accounts = crate::accounts::Store::new(accounts.clone());
                let snapshot = accounts.snapshot().unwrap();
                let row = &snapshot.accounts[0];
                let selected = accounts.select_batch(snapshot.revision.as_deref(), &[row.id.clone()]).unwrap();
                let guard = selected.guard_for(&row.id).unwrap().unwrap();
                let binding = row.primary_role.as_ref().unwrap();
                let mismatch = crate::accounts::Binding { name: "Different".into(), ..binding.clone() };
                assert!(service.inspect_auto_gem_foreground(&guard, &row.account, row.channel, &mismatch).is_err());
                let (state, revision) = service.inspect_auto_gem_foreground(&guard, &row.account, row.channel, binding).unwrap().unwrap();
                let role = state.selected.unwrap();
                let stopped = tokio_util::sync::CancellationToken::new();
                stopped.cancel();
                assert!(service.run_auto_gem_foreground(state.generation, revision, role.clone(), execution.clone(), stopped).await.is_err());
                let result = service.run_auto_gem_foreground(state.generation, revision, role, execution, tokio_util::sync::CancellationToken::new()).await;
                assert!(service.snapshot().await.connected, "normal batch operation must not close borrowed foreground");
                result
            } else if prepared {
                let expected = service.operation_revision();
                service.run_prepared_tasks_after_preparation(args.0, args.1, args.2, args.3, execution, Some(expected)).await
            } else {
                service.run_admitted_tasks(args.0, args.1, args.2, args.3, execution).await
            };
            let r = batch.map(|mut b| {
                assert_eq!(b.results.len(), 1);
                b.results.remove(0)
            });
            service.disconnect().await;
            r
        };
        let (result, (), trace) = tokio::join!(
            Box::pin(caller),
            Box::pin(actor.unwrap().run()),
            Box::pin(gem_peer(&mut peer, &mut w, fault, native_started, &source))
        );
        eprintln!(
            "[gemrealm-runtime] fault={fault:?} result={:?} commands={:?} writes={:?}",
            result.as_ref().map(|r| (&r.kind, r.done, &r.detail)),
            trace.commands,
            trace.writes
        );
        assert_eq!(http.completed().0, 0);
        assert_eq!(fs::read(source.join("task_params.json")).unwrap(), original);
        assert_eq!(
            fs::read(root.path().join("settings.protected")).unwrap(),
            protected
        );
        let care_state = bound.map(|b| b.finish().ledger.value().clone());
        let path = source.join("diamond_spending.sqlite3");
        GemRun {
            result,
            trace,
            _seed: seed,
            root,
            source,
            path,
            free,
            care_state,
        }
    })
}
fn auto_gem_run(
    world: GemWorld,
    fault: GemFault,
    shared: Option<(PathBuf, PathBuf)>,
    input: crate::AutoGemOccupation,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = GemRun>>> {
    let mut saved = options();
    saved["target_name"] = json!("Target2");
    saved["do_rob"] = json!(true);
    saved["buy_rob"] = json!(true);
    saved["max_buy"] = json!(4);
    gem_run_with_invocation(world, saved, fault, shared, false, None, Some(input))
}

#[tokio::test]
async fn gemrealm_auto_occupy_preview_uses_vip_and_skips_stale_player_hole() {
    let mut w = GemWorld::new();
    w.vip = 4;
    w.holes.get_mut(&(1, 2)).unwrap()["left_time"] = json!(0);
    w.holes.insert((2, 6), json!({"page_id":2,"hole_id":6,"rid":0,"name":"","power":0,"left_time":0,"occupy_begin_time":0,"income":[]}));
    let r = auto_gem_run(w, GemFault::None, None, crate::AutoGemOccupation::new(true, 5, true, 4).unwrap()).await;
    let row = r.result.as_ref().unwrap();
    assert_eq!(row.kind, Kind::Queried, "{}", row.detail);
    assert!(row.detail.contains("VIP 4") && row.detail.contains("房间 2，坑位 6"), "{}", row.detail);
    assert!(r.trace.writes.is_empty() && gem_rows(&r.path).is_empty());
    assert!(!r.source.join("gem_claims.json").exists());
}

#[tokio::test]
async fn gemrealm_auto_occupy_retains_held_mine_even_with_explicit_purchase_budget() {
    let mut w = GemWorld::new();
    w.state["rob_free_cnt"] = json!(0);
    w.state["occupy_page_id"] = json!(1);
    w.state["occupy_hole_id"] = json!(1);
    w.state["occupy_time"] = json!(NOW - 200);
    let mut held = w.holes[&(1, 1)].clone();
    held["rid"] = json!(7);
    held["name"] = json!("Fixture");
    held["left_time"] = json!(28600);
    held["occupy_begin_time"] = json!(NOW - 200);
    w.holes.insert((1, 1), held);
    let r = auto_gem_run(w, GemFault::None, None, crate::AutoGemOccupation::new(false, 5, true, 4).unwrap()).await;
    let row = r.result.as_ref().unwrap();
    assert!(row.detail.contains("保留已有占领"), "{}", row.detail);
    assert!(r.trace.writes.is_empty() && gem_rows(&r.path).is_empty());
    let claims: Value = serde_json::from_slice(&fs::read(r.source.join("gem_claims.json")).unwrap()).unwrap();
    assert_eq!(claims["ns_300@1,1"]["ts"], NOW - 200);
    assert!(!r.trace.commands.iter().any(|(cmd, _)| *cmd == 30700));
}

#[tokio::test]
async fn gemrealm_auto_occupy_receipt_reopens_and_pending_blocks_saved_mode() {
    let auto = crate::AutoGemOccupation::new(false, 5, false, 0).unwrap();
    let r = auto_gem_run(GemWorld::new(), GemFault::None, None, auto.clone()).await;
    let row = r.result.as_ref().unwrap();
    assert_eq!(row.kind, Kind::Completed, "{}", row.detail);
    assert_eq!(r.trace.writes, vec![(30703, json!({"page_id":1,"hole_id":1,"rob_type":2}))]);
    let rows = gem_rows(&r.path);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["state"], "complete");
    let claims: Value = serde_json::from_slice(&fs::read(r.source.join("gem_claims.json")).unwrap()).unwrap();
    assert_eq!(claims["ns_300@1,1"]["name"], "Fixture");
    assert_eq!(rows[0]["before"]["options"]["_auto_occupy"]["vipGate"], 5);
    let id = crate::spending::identity("recruit71", "gjx", 7, "ns_300").unwrap();
    assert!(!crate::economic::Journal::for_role(&r.path, &id, 7, "ns_300").unwrap().gemrealm_pending().unwrap());

    let unknown = auto_gem_run(GemWorld::new(), GemFault::NoAck, None, auto).await;
    assert!(!unknown.source.join("gem_claims.json").exists());
    let rows = gem_rows(&unknown.path);
    assert_eq!(rows.len(), 1);
    assert_ne!(rows[0]["state"], "complete");
    let mut next_day = GemWorld::new();
    next_day.now += 86400;
    let blocked = gem_run(next_day, options(), GemFault::None, Some((unknown.source.clone(), unknown.free.clone())), false).await;
    assert!(blocked.trace.writes.is_empty());
    assert_eq!(gem_rows(&unknown.path), rows);
}

#[tokio::test]
async fn gemrealm_auto_occupy_claim_write_failure_does_not_reclassify_confirmed_occupation() {
    let auto = crate::AutoGemOccupation::new(false, 5, false, 0).unwrap();
    let r = auto_gem_run(GemWorld::new(), GemFault::ClaimProjectionDenied, None, auto).await;
    let row = r.result.as_ref().unwrap();
    assert_eq!(row.kind, Kind::Completed, "{}", row.detail);
    assert_eq!(r.trace.writes.len(), 1);
    assert_eq!(gem_rows(&r.path)[0]["state"], "complete");
    assert!(row.detail.contains("认领记录未保存"), "{}", row.detail);
    assert!(!r.source.join("gem_claims.json").exists());
}

#[tokio::test]
async fn gemrealm_auto_occupy_borrows_exact_saved_foreground_without_closing_it() {
    let auto = crate::AutoGemOccupation::new(true, 5, false, 0).unwrap();
    let r = auto_gem_run(GemWorld::new(), GemFault::BorrowForeground, None, auto).await;
    let row = r.result.as_ref().unwrap();
    assert_eq!(row.kind, Kind::Queried, "{}", row.detail);
    assert!(r.trace.writes.is_empty());
}

pub(in crate::transport) fn gem_rows(path: &Path) -> Vec<Value> {
    if !path.exists() {
        return vec![];
    }
    let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let exists: bool = db
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='gemrealm_attempts_v1')",
            [],
            |r| r.get(0),
        )
        .unwrap();
    if !exists {
        return vec![];
    }
    let mut q = db
        .prepare("SELECT record_json FROM gemrealm_attempts_v1 ORDER BY rowid")
        .unwrap();
    let rows = q
        .query_map([], |r| r.get::<_, String>(0))
        .unwrap()
        .map(|r| serde_json::from_str(&r.unwrap()).unwrap())
        .collect();
    rows
}

const LOCAL_GEM_ACCOUNTS: [&str; 2] = ["gem-local-primary", "gem-local-alias"];

fn gem_local_workspace(options: Value) -> tempfile::TempDir {
    let root = tempfile::tempdir().unwrap();
    let settings = Store::new(root.path().join("settings-v1.protected"));
    let revision = settings.create_local_workspace(None).unwrap().revision;
    settings.save_task(revision.as_deref(), "gemrealm", options).unwrap();
    let accounts = AccountStore::new(root.path().join("accounts-v1.json"));
    let mut revision = None;
    for (account, rid) in [(LOCAL_GEM_ACCOUNTS[0], 7), (LOCAL_GEM_ACCOUNTS[1], 7), ("gem-local-protected", 13)] {
        let mut row = NewAccount::temporary(account.into(), "synthetic-password".into(), Channel::Gjx);
        row.enabled = rid == 7;
        row.binding = Some(Binding { rid, server_id: "ns_300".into(), name: "Fixture".into() });
        revision = accounts.add(revision.as_deref(), row).unwrap().revision;
    }
    root
}

#[inline(never)]
fn run_gem_local<'a>(
    root: &'a Path, account: &'static str, mut world: GemWorld, fault: GemFault,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = (crate::free_rewards::ResultSummary, GemTrace)> + 'a>> {
    Box::pin(async move {
        let settings = Store::new(root.join("settings-v1.protected"));
        let saved = settings.snapshot().unwrap();
        let source = settings.legacy_source().unwrap().unwrap();
        let accounts = AccountStore::new(root.join("accounts-v1.json"));
        let library = accounts.snapshot().unwrap();
        let id = library.accounts.iter().find(|row| row.account == account).unwrap().id.clone();
        let selected = accounts.select_batch(library.revision.as_deref(), &[id.clone()]).unwrap();
        let guard = selected.guard_for(&id).unwrap().unwrap();
        let execution = ExecutionAdmission::load(&settings, saved.revision.as_deref(), &root.join("free-rewards-v1.sqlite3"))
            .unwrap().for_daily_dungeon_lobby();
        let (session, mut actor, mut peer, scope, _) =
            crate::transport::close_diagnostic_tests::seeded_actor274(7, world.now).await;
        actor.heartbeat_interval = Duration::from_secs(600);
        let started = actor.native_clock.as_ref().unwrap().sampled_at_for_test();
        let clock = actor.native_clock.as_ref().unwrap().observation(session.scope_nonce()).unwrap();
        let role = crate::login::gateway::Role { rid: 7, server_id: "ns_300".into(), name: "Fixture".into(), level: 80 };
        let authority = Authority::selected_account274(&root.join("leases"), session, scope, clock,
            Constraints::role_day(), execution, guard, Purpose::Manual, role, account).await;
        let (service, execution, http) = authority.arena315_into_service().await;
        http.repeat_first_pending_for_fixture(1);
        let caller = async {
            let result = service.run_prepared_tasks(vec!["gemrealm".into()], 7, 7, "ns_300".into(), execution).await;
            service.disconnect().await;
            result.unwrap().results.remove(0)
        };
        let (result, (), trace) = tokio::join!(Box::pin(caller), Box::pin(actor.run()),
            Box::pin(gem_peer(&mut peer, &mut world, fault, started, &source)));
        assert_eq!(http.completed().0, 0);
        assert!(!source.join("task_params.json").exists());
        (result, trace)
    })
}

#[tokio::test]
async fn gemrealm_local_workspace_preserves_saved_targets_and_own_role_protection() {
    let root = gem_local_workspace(json!({"dry_run":false,"do_occupy":true,"nemesis_name":"Target5","nemesis_id":13,"max_act":1}));
    let (row, trace) = run_gem_local(root.path(), LOCAL_GEM_ACCOUNTS[0], GemWorld::new(), GemFault::None).await;
    assert_eq!(row.kind, Kind::Skipped, "{}", row.detail);
    assert!(trace.commands.contains(&(30706, json!({"page_id":5,"hole_id":2}))));
    assert!(trace.writes.is_empty());
    assert!(gem_rows(&root.path().join("legacy/diamond_spending.sqlite3")).is_empty());
}

#[tokio::test]
async fn gemrealm_local_workspace_transfers_confirmed_and_unknown_attempts_without_replay() {
    let root = gem_local_workspace(json!({"dry_run":false,"do_occupy":true,"max_act":1}));
    let settings_path = root.path().join("settings-v1.protected");
    let accounts_path = root.path().join("accounts-v1.json");
    let journal = root.path().join("legacy/diamond_spending.sqlite3");
    let settings = fs::read(&settings_path).unwrap();
    let accounts = fs::read(&accounts_path).unwrap();
    let expected = [(30703, json!({"page_id":1,"hole_id":1,"rob_type":2}))];

    let (row, trace) = run_gem_local(root.path(), LOCAL_GEM_ACCOUNTS[0], GemWorld::new(), GemFault::None).await;
    assert_eq!((row.kind, row.done), (Kind::Completed, 1), "{}", row.detail);
    assert_eq!(trace.writes, expected);
    assert_eq!(trace.controls, [20001, 20062]);
    let identity = crate::spending::identity(LOCAL_GEM_ACCOUNTS[0], Channel::Gjx.id(), 7, "ns_300").unwrap();
    assert!(!crate::economic::Journal::for_role(&journal, &identity, 7, "ns_300").unwrap().gemrealm_pending().unwrap());

    let mut next = GemWorld::new();
    next.now += 86400;
    next.state["end_time"] = json!(next.now + 86400);
    let (row, trace) = run_gem_local(root.path(), LOCAL_GEM_ACCOUNTS[0], next, GemFault::NoAck).await;
    assert_eq!(row.kind, Kind::Pending, "{}", row.detail);
    assert_eq!(trace.writes, expected);
    assert_eq!(fs::read(settings_path).unwrap(), settings);
    assert_eq!(fs::read(accounts_path).unwrap(), accounts);
    let original = gem_rows(&journal);
    assert_eq!(original.len(), 2);
    assert_eq!(original[0]["state"], "complete");
    assert_eq!(original[1]["state"], "wire_entered");
    for row in &original {
        let source = &row["before"]["source"]["sourceReceipt"];
        assert_eq!(source["schema"], 2);
        assert!(source["raw_sources"].as_object().unwrap().values().all(Value::is_null));
    }
    let db = Connection::open_with_flags(&journal, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    assert_eq!(db.query_row::<u32, _, _>("SELECT COUNT(*) FROM entries", [], |r| r.get(0)).unwrap(), 0);
    drop(db);

    const PASSWORD: &str = "synthetic-gem-transfer";
    let before = fs::read(&journal).unwrap();
    let mut sealed = Vec::new();
    crate::migration::export(root.path(), PASSWORD, |bytes| { sealed.extend_from_slice(bytes); Ok(()) }).unwrap();
    let device = tempfile::tempdir().unwrap();
    assert!(crate::migration::import(device.path(), &sealed, PASSWORD).unwrap().generation_changed);
    let generation = crate::migration::generation::folder(device.path()).unwrap();
    let received = generation.join("legacy/diamond_spending.sqlite3");
    assert_eq!(fs::read(&received).unwrap(), before);
    let mut later = GemWorld::new();
    later.now += 2 * 86400;
    later.state["end_time"] = json!(later.now + 86400);
    let (row, trace) = run_gem_local(&generation, LOCAL_GEM_ACCOUNTS[1], later, GemFault::None).await;
    assert_eq!(row.kind, Kind::Pending, "{}", row.detail);
    assert!(trace.writes.is_empty());
    assert_eq!(gem_rows(&received), original);
    assert_eq!(fs::read(&received).unwrap(), before);
    assert_eq!(fs::read(&journal).unwrap(), before);
}

#[tokio::test]
async fn gemrealm_five_native_rooms_empty_occupation_and_type30_whole_battle() {
    let r = gem_run(GemWorld::new(), options(), GemFault::None, None, false).await;
    assert_eq!(r.result.as_ref().unwrap().kind, Kind::Completed);
    assert_eq!(r.result.as_ref().unwrap().done, 1);
    assert_eq!(
        r.trace
            .commands
            .iter()
            .filter(|(c, _)| *c == 30700)
            .map(|(_, v)| v["page_id"].as_u64().unwrap())
            .collect::<Vec<_>>(),
        vec![1, 2, 3, 4, 5]
    );
    assert_eq!(
        r.trace.writes,
        vec![(30703, json!({"page_id":1,"hole_id":1,"rob_type":2}))]
    );
    assert_eq!(r.trace.controls, vec![20001, 20062]);
    assert!(gem_rows(&r.path).iter().all(|r| r["state"] == "complete"));
}
#[tokio::test]
async fn gemrealm_exact_target_tier_and_independent_rob_log_rewards() {
    let mut w = GemWorld::new();
    w.state["occupy_page_id"] = json!(1);
    w.state["occupy_hole_id"] = json!(1);
    let mut o = options();
    o["do_occupy"] = json!(false);
    o["do_rob"] = json!(true);
    o["target_name"] = json!("Target5");
    o["target_rid"] = json!(13);
    o["tiers"] = json!("mid");
    let r = gem_run(w, o, GemFault::None, None, false).await;
    assert_eq!(r.result.as_ref().unwrap().kind, Kind::Completed);
    assert_eq!(
        r.trace.writes.last().unwrap(),
        &(30703, json!({"page_id":5,"hole_id":2,"rob_type":1}))
    );
}

#[tokio::test]
async fn gemrealm_shortcut_uses_exact_ephemeral_target_and_reopens_its_receipt() {
    let mut saved = options();
    saved["target_name"] = json!("Target2");
    saved["nemesis_id"] = json!(10);
    saved["dry_run"] = json!(true);
    let input = crate::tasks::GemShortcut::new(" Target5 ".into(), 5.5).unwrap();
    let mut world = GemWorld::new();
    world.holes.get_mut(&(1,2)).unwrap()["name"] = json!("Target50");
    let run = gem_run_with_shortcut(world, saved, GemFault::None, None, false, Some(input)).await;
    let row = run.result.as_ref().unwrap();
    assert_eq!(&row.kind, &Kind::Completed, "{}", row.detail);
    assert_eq!(run.trace.writes, vec![(30703,json!({"page_id":5,"hole_id":2,"rob_type":2}))]);
    let rows = gem_rows(&run.path);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["state"], "complete");
    assert_eq!(rows[0]["before"]["options"]["target_name"], "Target5");
    assert_eq!(rows[0]["before"]["options"]["cutoff_hours"], 5.5);
    let identity = crate::spending::identity("recruit71","gjx",7,"ns_300").unwrap();
    let journal = crate::economic::Journal::for_role(&run.path, &identity, 7, "ns_300").unwrap();
    assert!(!journal.gemrealm_pending().unwrap());
    let saved: Value = serde_json::from_slice(&fs::read(run.source.join("task_params.json")).unwrap()).unwrap();
    assert_eq!(saved["gemrealm"]["target_name"], "Target2");
    assert_eq!(saved["gemrealm"]["dry_run"], true);
}

#[tokio::test]
async fn gemrealm_shortcut_absent_target_and_cutoff_boundary_never_fall_back() {
    for name in ["Target", "Target5"] {
        let mut world = GemWorld::new();
        world.state["occupy_page_id"] = json!(1);
        world.state["occupy_hole_id"] = json!(1);
        let input = crate::tasks::GemShortcut::new(name.into(), 1.0).unwrap();
        let run = gem_run_with_shortcut(world, options(), GemFault::None, None, false, Some(input)).await;
        assert!(run.result.is_ok(),"{}",run.result.as_ref().err().map(String::as_str).unwrap_or(""));
        assert!(run.trace.writes.is_empty(),"{:?}",run.trace.writes);
        assert!(gem_rows(&run.path).is_empty());
    }
}

#[tokio::test]
async fn gemrealm_shortcut_below_cutoff_settles_abandon_before_occupying_exact_target() {
    let mut world = GemWorld::new();
    world.state["occupy_page_id"] = json!(1);
    world.state["occupy_hole_id"] = json!(1);
    world.state["occupy_time"] = json!(NOW - 3600);
    world.holes.insert((1,1), json!({"page_id":1,"hole_id":1,"rid":7,"name":"Fixture","power":1000,
        "left_time":3600,"occupy_begin_time":NOW-3600,"income":[]}));
    let input = crate::tasks::GemShortcut::new("Target5".into(), 1.25).unwrap();
    let run = gem_run_with_shortcut(world, options(), GemFault::None, None, false, Some(input)).await;
    let row = run.result.as_ref().unwrap();
    assert_eq!(row.kind, Kind::Completed, "{}", row.detail);
    assert_eq!(run.trace.writes, vec![
        (30702,json!({"page_id":1,"hole_id":1})),
        (30703,json!({"page_id":5,"hole_id":2,"rob_type":2})),
    ]);
    let rows = gem_rows(&run.path);
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().all(|row| row["state"] == "complete"));
}

#[tokio::test]
async fn gemrealm_shortcut_unknown_attempt_blocks_a_different_shortcut_and_the_saved_entry() {
    let input = crate::tasks::GemShortcut::new("Target5".into(), 7.0).unwrap();
    let run = gem_run_with_shortcut(GemWorld::new(), options(), GemFault::NoAck, None, false, Some(input)).await;
    assert_eq!(run.result.as_ref().unwrap().kind, Kind::Pending);
    let original = gem_rows(&run.path);
    assert_eq!(original.len(), 1);
    assert_ne!(original[0]["state"], "complete");
    for input in [Some(crate::tasks::GemShortcut::new("Target4".into(), 7.0).unwrap()), None] {
        let retry = gem_run_with_shortcut(GemWorld::new(), options(), GemFault::None,
            Some((run.source.clone(), run.free.clone())), false, input).await;
        assert_eq!(retry.result.unwrap().kind, Kind::Pending);
        assert!(retry.trace.writes.is_empty());
        assert_eq!(gem_rows(&retry.path), original);
    }
}
#[tokio::test]
async fn gemrealm_explicit200_buy_uses_existing_other_policy_then_challenge() {
    let mut w = GemWorld::new();
    w.state["rob_free_cnt"] = json!(0);
    let mut o = options();
    o["buy_rob"] = json!(true);
    o["max_buy"] = json!(1);
    let r = gem_run(w, o, GemFault::None, None, false).await;
    assert_eq!(r.result.as_ref().unwrap().kind, Kind::Completed);
    assert_eq!(
        r.trace.writes.iter().map(|r| r.0).collect::<Vec<_>>(),
        vec![30701, 30703]
    );
    let db = Connection::open(&r.path).unwrap();
    let debit: (u32, u32, String) = db
        .query_row(
            "SELECT reserved,spent,state FROM entries WHERE category='other'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(debit, (200, 200, "confirmed".into()));
}
#[tokio::test]
async fn gemrealm_preview_zero_disabled_existing_count_and_foreign_combat_no_mutation() {
    for case in 0..5 {
        let mut w = GemWorld::new();
        let mut o = options();
        match case {
            0 => o["dry_run"] = json!(true),
            1 => o["max_act"] = json!(0),
            2 => o["do_occupy"] = json!(false),
            3 => w.state["rob_free_cnt"] = json!(0),
            _ => {}
        }
        let r = gem_run(
            w,
            o,
            if case == 4 {
                GemFault::Busy
            } else {
                GemFault::None
            },
            None,
            false,
        )
        .await;
        assert!(r.trace.writes.is_empty(), "case{case}");
    }
}
#[tokio::test]
async fn gemrealm_unknown_partial_reopen_alias_next_day_never_replays_other_producers_blocked() {
    for fault in [GemFault::NoAck, GemFault::Partial] {
        let r = gem_run(GemWorld::new(), options(), fault, None, false).await;
        let raw = gem_rows(&r.path);
        assert_eq!(raw.len(), 1);
        assert_ne!(raw[0]["state"], "complete");
        if fault == GemFault::Partial {
            assert_eq!(r.trace.partial, vec![30703]);
        }
        for day in [0, 86400] {
            let mut w = GemWorld::new();
            w.now += day;
            let again = gem_run(
                w,
                options(),
                GemFault::None,
                Some((r.source.clone(), r.free.clone())),
                false,
            )
            .await;
            assert!(again.trace.writes.is_empty());
            assert_eq!(gem_rows(&r.path), raw);
        }
        crate::economic::assert_combination_pending_original(&r.path, 7, "ns_300", true);
        crate::economic::assert_combination_pending_original(&r.path, 9, "ns_300", false);
        let mut other = GemWorld::new();
        other.rid = 9;
        let completed = gem_run(
            other,
            options(),
            GemFault::None,
            Some((r.source.clone(), r.free.clone())),
            false,
        )
        .await;
        assert_eq!(completed.result.as_ref().unwrap().kind, Kind::Completed);
        assert_eq!(gem_rows(&r.path)[0], raw[0]);
    }
}
#[tokio::test]
async fn gemrealm_ack_result_counter_credit_target_refund_role_day_and_source_faults_remain_unknown(
) {
    for fault in [
        GemFault::NoResult,
        GemFault::WrongCount,
        GemFault::WrongCredit,
        GemFault::WrongTarget,
        GemFault::GoldDip,
        GemFault::ForeignRole,
        GemFault::Day,
        GemFault::Source,
    ] {
        let mut o = options();
        o["battle_wait"] = json!(2);
        let r = gem_run(GemWorld::new(), o, fault, None, false).await;
        assert_eq!(r.trace.writes.len(), 1, "{fault:?}");
        let rows = gem_rows(&r.path);
        assert_eq!(rows.len(), 1, "{fault:?}");
        assert_ne!(rows[0]["state"], "complete", "{fault:?}");
    }
}
#[tokio::test]
async fn gemrealm_current_resume_never_new_challenge_and_foreign_resume_refuses() {
    let r = gem_run(GemWorld::new(), options(), GemFault::Resume, None, false).await;
    assert!(r.trace.writes.is_empty());
    assert!(r.trace.controls.contains(&20028));
    assert_eq!(r.result.unwrap().kind, Kind::Completed);
    let bad = gem_run(
        GemWorld::new(),
        options(),
        GemFault::ForeignResume,
        None,
        false,
    )
    .await;
    assert!(bad.trace.writes.is_empty());
    assert!(!bad.trace.controls.contains(&20028));
}
#[tokio::test]
async fn gemrealm_empty_saved_formation_is_filled_and_reloaded_before_challenge() {
    let mut w = GemWorld::new();
    w.form["pos_info"] = json!([]);
    let r = gem_run(w, options(), GemFault::None, None, false).await;
    assert_eq!(r.result.as_ref().unwrap().kind, Kind::Completed);
    assert_eq!(
        r.trace.writes.iter().map(|r| r.0).collect::<Vec<_>>(),
        vec![11212, 30703]
    );
    assert_eq!(r.trace.writes[0].1["pos_info"].as_array().unwrap().len(), 6);
}
#[tokio::test]
async fn gemrealm_caretaker_actual_bound_profile_runs_same_actor_preserves_false_zero() {
    let mut o = options();
    o["dry_run"] = json!(true);
    o["max_act"] = json!(0);
    o["do_occupy"] = json!(false);
    let mut world=GemWorld::new();world.state["end_time"]=json!(NOW+120);
    let r = gem_run(world, o, GemFault::None, None, true).await;
    assert_eq!(r.result.as_ref().unwrap().kind, Kind::Completed);
    assert_eq!(r.trace.writes.len(), 1);
    let identity = crate::spending::identity("recruit71", "gjx", 7, "ns_300").unwrap();
    let state = r.care_state.unwrap();
    assert_eq!(state["roles"][&identity]["gem_state"], "done");
    assert_eq!(state["roles"][&identity]["gem_snapshot"]["occupy_page_id"],1);
    assert_eq!(state["roles"][&identity]["gem_snapshot"]["end_time"],NOW+120);
    assert!(state["roles"][&identity]["gem_snapshot"].get("state").is_none());
    assert_eq!(state["roles"][&identity]["gem_next_at"],json!(f64::from(NOW+120)));
    let rows = gem_rows(&r.path);
    assert_eq!(
        rows[0]["before"]["source"]["source"]["gemrealm"]["gemrealm"]["max_act"],
        0
    );
    assert_eq!(rows[0]["before"]["options"]["max_act"], 1);
    assert_eq!(rows[0]["before"]["source"]["caretaker"]["task"], "gem");
}
#[test]
fn gemrealm_original_names_booleans_zero_and_policy_selection() {
    for target in [json!(true),json!(42),json!(["wrong"]),json!({"wrong":true})]{assert!(gem::Options::parse(gem::Task::Gem,Some(&json!({"do_rob":true,"target_name":target}))).is_err());}

    let o = options();
    assert_eq!(
        gem::Options::parse(gem::Task::Gem, Some(&o))
            .unwrap()
            .saved(),
        &o
    );
    assert!(gem::Options::parse(gem::Task::Gem, Some(&json!({"dry_run":"false"}))).is_err());
    assert!(gem::Options::parse(gem::Task::Gem, Some(&json!({"assassinate":true}))).is_err());
    assert!(gem::targets::name_matches(" Ｔｅｓｔ ", "Test", true));
    let mut o = options();
    o["max_act"] = json!(0);
    assert!(!gem::Options::parse(gem::Task::Gem, Some(&o))
        .unwrap()
        .writes());
}

#[test]
fn gemrealm_legacy_pending_unknown_fields_preserved_and_lock_released_after_rejection() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("gem_care_receipts");
    fs::create_dir(&dir).unwrap();
    let role = crate::login::gateway::Role {
        rid: 7,
        server_id: "ns_300".into(),
        name: "Fixture".into(),
        level: 80,
    };
    let key = crate::legacy_giftcode::role_digest(7, "ns_300").unwrap();
    let path = dir.join(format!("{key}.json"));
    let bytes=serde_json::to_vec(&json!({"schema":1,"role":[7,"ns_300"],"pending":{"day":123,"opaque":null},"losses":[],"future":{"false":false,"zero":0}})).unwrap();
    fs::write(&path, &bytes).unwrap();
    assert!(crate::settings::gemrealm_legacy::Legacy::capture(root.path(), &role).is_err());
    assert_eq!(fs::read(&path).unwrap(), bytes);
    assert!(!path.with_extension("lock").exists());
}

#[tokio::test]
async fn gemrealm_caretaker_stop_before_actual_socket_keeps_pending_and_sends_no_game_mutation() {
    let r = gem_run(GemWorld::new(), options(), GemFault::CareStop, None, true).await;
    assert!(r.trace.writes.is_empty());
    let identity = crate::spending::identity("recruit71", "gjx", 7, "ns_300").unwrap();
    assert_eq!(
        r.care_state.unwrap()["roles"][&identity]["gem_state"],
        "blocked"
    );
}
