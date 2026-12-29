//! Complete Store/Service/Actor/real TCP/SQLite purchase tests. No live game traffic.
use super::*;
use crate::shop_purchase as purchase;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PurchaseFault {
    None,
    MissingAck,
    NoStock,
    NoReward,
    WrongDebit,
    WrongAck,
    GoldDipRefund,
    ForeignRole,
    Day,
    Source,
    Partial,
    SecondUnknown,
    StalePrice,
    DuplicateAck,
}
struct PurchaseWorld {
    rid: u32,
    now: u32,
    task: &'static str,
    wallet: Value,
    bags: std::collections::BTreeMap<u16, Vec<Value>>,
    pages: std::collections::BTreeMap<String, Value>,
    used: bool,
    writes: u32,
}
impl PurchaseWorld {
    fn new(task: &'static str) -> Self {
        let mut out = Self {
            rid: 7,
            now: NOW,
            task,
            wallet: native(
                10302,
                json!({"lev":80,"gold":10000,"red_gold":100,"coin":20000,"guild":100000,"arena_cent":100000,"secret_coin":100000,"energy":100,"energy_max":50000}),
            ),
            bags: std::collections::BTreeMap::from([
                (10500, vec![]),
                (10501, vec![]),
                (10502, vec![]),
                (10503, vec![]),
            ]),
            pages: Default::default(),
            used: false,
            writes: 0,
        };
        if task == "exchange" {
            out.pages.insert("13403:9".into(),native(13403,json!({"type":9,"code":1,"msg":"","refresh_time":NOW+3600,"item_list":[{"order":3,"item_id":14001,"item_num":2,"price":10,"discount":10,"pay_type":10450,"has_buy":0,"limit_count":2},{"order":4,"item_id":14002,"item_num":1,"price":10,"discount":10,"pay_type":10450,"has_buy":0,"limit_count":1}]})));
            out.pages.insert("16660".into(),native(16660,json!({"holiday_exchanges":[{"bid":993066,"exchange_name":"Fixture","need_id":10450,"end_time":NOW+3600,"exchange_list":[{"aim":8,"aim_str":"Fixture event","buy_count":0,"limit_buy":2,"expend_id":10450,"expend_num":5,"aim_args":[],"item_list":[{"bid":14003,"num":3}]}]}]})));
            out.bags
                .get_mut(&10500)
                .unwrap()
                .push(item(10500, 1, 10450, 100));
        } else {
            for shop in [1, 5, 6, 82] {
                out.pages.insert(
                    format!("13401:{shop}"),
                    native(
                        13401,
                        json!({"type":shop,"code":1,"is_half":0,"item_list":[]}),
                    ),
                );
            }
        }
        out
    }
    fn mutate(&mut self, command: u16, values: &Value, fault: PurchaseFault) -> Value {
        self.used = true;
        self.writes += 1;
        let (cost, currency, awards, reply) = match command {
            13407 => {
                let page = self
                    .pages
                    .get_mut(&format!("13403:{}", values["type"]))
                    .unwrap();
                let row = page["item_list"]
                    .as_array_mut()
                    .unwrap()
                    .iter_mut()
                    .find(|r| r["order"] == values["order"])
                    .unwrap();
                let count = values["num"].as_u64().unwrap();
                let result = (
                    row["discount"].as_u64().unwrap() * count,
                    row["pay_type"].as_u64().unwrap() as u32,
                    vec![(
                        row["item_id"].as_u64().unwrap() as u32,
                        row["item_num"].as_u64().unwrap() * count,
                    )],
                    native(
                        command,
                        json!({"code":1,"msg":"accepted","type":values["type"],"order":values["order"],"num":values["num"]}),
                    ),
                );
                if fault != PurchaseFault::NoStock {
                    row["has_buy"] = json!(row["has_buy"].as_u64().unwrap() + count);
                }
                result
            }
            16661 => {
                let page = self.pages.get_mut("16660").unwrap();
                let row = &mut page["holiday_exchanges"][0]["exchange_list"][0];
                let count = values["num"].as_u64().unwrap();
                let cost = row["expend_num"].as_u64().unwrap() * count;
                let awards = vec![(14003, 3 * count)];
                let bought = row["buy_count"].as_u64().unwrap() + count;
                if fault != PurchaseFault::NoStock {
                    row["buy_count"] = json!(bought);
                }
                (
                    cost,
                    10450,
                    awards,
                    native(
                        command,
                        json!({"code":1,"msg":"accepted","bid":values["bid"],"aim":values["aim"],"buy_count":bought}),
                    ),
                )
            }
            13402 => {
                let row = purchase::normal_rules().unwrap()["targets"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|r| r["id"] == values["eid"])
                    .unwrap();
                let owner = row["type"].as_u64().unwrap();
                let counter = if row["limit_day"] == 1 {
                    1
                } else if row["limit_week"].as_u64().unwrap() > 0 {
                    2
                } else {
                    0
                };
                let page = self.pages.get_mut(&format!("13401:{owner}")).unwrap();
                let mut ext = vec![];
                if counter != 0 {
                    let rows = page["item_list"].as_array_mut().unwrap();
                    let pos = rows.iter().position(|r| r["item_id"] == values["eid"]);
                    let count = pos.map_or(1, |i| rows[i]["ext"][0]["val"].as_u64().unwrap() + 1);
                    ext.push(json!({"key":counter,"val":count}));
                    if fault != PurchaseFault::NoStock {
                        let v = json!({"item_id":values["eid"],"ext":ext});
                        if let Some(i) = pos {
                            rows[i] = v;
                        } else {
                            rows.push(v);
                        }
                    }
                }
                let currency = match row["pay_type"].as_str().unwrap() {
                    "gold" => 3,
                    "guild" => 10,
                    "arena_cent" => 8,
                    _ => 42,
                };
                let cost = if row["discount"] == 0 {
                    row["price"].as_u64().unwrap()
                } else {
                    row["discount"].as_u64().unwrap()
                };
                (
                    cost,
                    currency,
                    vec![(
                        row["item_bid"].as_u64().unwrap() as u32,
                        row["item_num"].as_u64().unwrap(),
                    )],
                    native(
                        command,
                        json!({"code":1,"msg":"accepted","type":owner,"eid":values["eid"],"is_half":0,"ext":ext}),
                    ),
                )
            }
            _ => panic!("unowned purchase"),
        };
        let labels = crate::pyramid::Rules::asset_labels().unwrap();
        let debit = cost + u64::from(fault == PurchaseFault::WrongDebit);
        if let Some(label) = labels.get(&currency) {
            self.wallet[label] = json!(self.wallet[label].as_u64().unwrap() - debit);
        } else {
            let row = self
                .bags
                .get_mut(&10500)
                .unwrap()
                .iter_mut()
                .find(|r| r["base_id"] == currency)
                .unwrap();
            row["quantity"] = json!(row["quantity"].as_u64().unwrap() - debit);
        }
        if fault != PurchaseFault::NoReward {
            for (bid, amount) in awards {
                if let Some(label) = labels.get(&bid) {
                    self.wallet[label] = json!(self.wallet[label].as_u64().unwrap() + amount);
                } else {
                    let rows = self.bags.get_mut(&10500).unwrap();
                    if let Some(row) = rows.iter_mut().find(|r| r["base_id"] == bid) {
                        row["quantity"] = json!(row["quantity"].as_u64().unwrap() + amount);
                    } else {
                        rows.push(item(10500, 100 + rows.len() as u32, bid, amount as u32));
                    }
                }
            }
        }
        reply
    }
}
#[derive(Default)]
struct PurchaseTrace {
    commands: Vec<u16>,
    writes: Vec<(u16, Value)>,
    partial: Vec<u16>,
    workspace_writes_locked: usize,
}
async fn purchase_peer(
    peer: &mut TcpStream,
    world: &mut PurchaseWorld,
    fault: PurchaseFault,
    started: Instant,
    source: &Path,
) -> PurchaseTrace {
    let mut trace = PurchaseTrace::default();
    let mut pages = 0;
    loop {
        let mut head = [0; 4];
        if tokio::time::timeout(Duration::from_secs(90), peer.read_exact(&mut head))
            .await
            .unwrap()
            .is_err()
        {
            break;
        }
        let len = u32::from_be_bytes(head) as usize;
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
        let mut reply = if purchase::MUTATIONS.contains(&command) {
            if !source.join("task_params.json").exists() {
                let original = fs::OpenOptions::new().read(true).write(true)
                    .open(source.join("unattended.lock")).unwrap();
                assert!(fs2::FileExt::try_lock_exclusive(&original).is_err());
                trace.workspace_writes_locked += 1;
            }
            trace.writes.push((command, values.clone()));
            if fault == PurchaseFault::MissingAck
                || fault == PurchaseFault::SecondUnknown && world.writes == 1
            {
                continue;
            }
            let mut ack = world.mutate(command, &values, fault);
            if fault == PurchaseFault::WrongAck {
                ack[if command == 13402 {
                    "eid"
                } else if command == 13407 {
                    "order"
                } else {
                    "aim"
                }] = json!(999);
            }
            if fault == PurchaseFault::Source {
                equal_replace(&source.join("task_params.json"));
            }
            let mut reply = frame(command, ack);
            if fault == PurchaseFault::DuplicateAck {
                reply.extend(reply.clone());
            }
            if fault == PurchaseFault::GoldDipRefund {
                let gold = world.wallet["gold"].as_u64().unwrap();
                reply.extend(frame(10305, json!({"assets":[{"label":3,"val":gold-1}]})));
                reply.extend(frame(10305, json!({"assets":[{"label":3,"val":gold}]})));
            }
            reply
        } else {
            match command {
                1199 => frame(
                    command,
                    json!({"time":world.now+started.elapsed().as_secs()as u32+if world.used&&fault==PurchaseFault::Day{86400}else{0}}),
                ),
                10300 => {
                    let mut bytes = frame(
                        10301,
                        json!({"rid":if world.used&&fault==PurchaseFault::ForeignRole{99}else{world.rid},"srv_id":"ns_300","name":"Fixture","lev":80}),
                    );
                    bytes.extend(frame(10302, world.wallet.clone()));
                    bytes
                }
                10500..=10503 => frame(
                    command,
                    json!({"volume":1000,"open_times":0,"item_list":world.bags[&command]}),
                ),
                13401 | 13403 => {
                    let key = format!("{command}:{}", values["type"]);
                    pages += 1;
                    if fault == PurchaseFault::StalePrice && pages == 2 && command == 13403 {
                        world.pages.get_mut(&key).unwrap()["item_list"][0]["discount"] = json!(9);
                    }
                    frame(command, world.pages[&key].clone())
                }
                16660 => frame(command, world.pages["16660"].clone()),
                _ => panic!("unexpected shop read {command}"),
            }
        };
        if peer.write_all(&reply).await.is_err() {
            break;
        }
    }
    trace
}
struct PurchaseRun {
    _seed: Option<tempfile::TempDir>,
    result: Result<crate::free_rewards::ResultSummary, String>,
    trace: PurchaseTrace,
    root: tempfile::TempDir,
    source: PathBuf,
    free: PathBuf,
    path: PathBuf,
}
#[inline(never)]
fn purchase_run(
    mut world: PurchaseWorld,
    options: Value,
    fault: PurchaseFault,
    shared: Option<(PathBuf, PathBuf)>,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = PurchaseRun>>> {
    Box::pin(async move {
        let alias = if shared.is_some() {
            "purchase-alias"
        } else {
            "recruit71"
        };
        let seed = if shared.is_none() {
            Some(tempfile::tempdir().unwrap())
        } else {
            None
        };
        let params = json!({"arena":options235(0),(world.task):options});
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
            care["spending"]["categories"]["merchant"] = json!(1000);
            fs::write(
                source.join("unattended_settings.json"),
                serde_json::to_vec(&care).unwrap(),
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
        let free = execution.reward_admission().journal_path.clone();
        let mut peer = peer.unwrap();
        let _reset = crate::transport::shop_purchase_native::ShopPurchaseHookReset;
        if fault == PurchaseFault::Partial {
            crate::transport::shop_purchase_native::partial_next();
        }
        let task = world.task;
        let caller = async {
            let result = service
                .shop_purchase_original_service_fixture(execution, task)
                .await;
            service.disconnect().await;
            result
        };
        let (result, (), trace) = tokio::join!(
            caller,
            actor.unwrap().run(),
            purchase_peer(&mut peer, &mut world, fault, native_started, &source)
        );
        assert_eq!(http.completed().0, 0);
        assert_eq!(fs::read(source.join("task_params.json")).unwrap(), original);
        let path = source.join("diamond_spending.sqlite3");
        PurchaseRun {
            _seed: seed,
            result,
            trace,
            root,
            source,
            free,
            path,
        }
    })
}
fn purchase_rows(path: &Path) -> Vec<(String, String)> {
    if !path.exists() {
        return vec![];
    }
    let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let present: bool = db
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='shop_purchase_attempts_v1')",
            [],
            |r| r.get(0),
        )
        .unwrap();
    if !present {
        return vec![];
    }
    let mut q = db
        .prepare("SELECT id,record_json FROM shop_purchase_attempts_v1 ORDER BY rowid")
        .unwrap();
    let rows = q
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .collect::<rusqlite::Result<Vec<_>>>()
        .unwrap();
    rows
}
fn purchase_states(rows: &[(String, String)]) -> Vec<String> {
    rows.iter()
        .map(|(_, r)| {
            serde_json::from_str::<Value>(r).unwrap()["state"]
                .as_str()
                .unwrap()
                .into()
        })
        .collect()
}
fn exchange_options() -> Value {
    json!({"dry_run":false,"items":"9:3*2,evt:993066:8*2","allow_diamond":false,"max_items":5,"max_qty":1,"keep":"10450:50"})
}
#[tokio::test]
async fn purchase_exchange_shelf_and_event_confirm_exact_quantities_all_rewards_and_materials() {
    let run = purchase_run(
        PurchaseWorld::new("exchange"),
        exchange_options(),
        PurchaseFault::None,
        None,
    )
    .await;
    let result = run.result.unwrap();
    assert_eq!(result.kind, Kind::Completed, "{}", result.detail);
    assert_eq!(result.done, 2);
    assert_eq!(
        run.trace.writes.iter().map(|r| r.0).collect::<Vec<_>>(),
        [13407, 16661]
    );
    assert_eq!(run.trace.writes[0].1["num"], 2);
    assert_eq!(
        purchase_states(&purchase_rows(&run.path)),
        ["complete", "complete"]
    );
}
#[tokio::test]
async fn purchase_weekly_token_cart_confirms_native_limits_and_exact_original_counts() {
    let run = purchase_run(
        PurchaseWorld::new("mallbuy"),
        json!({"dry_run":false,"allow_tokens":true,"allow_unlimited":false,"max_total":11}),
        PurchaseFault::None,
        None,
    )
    .await;
    let result = run.result.unwrap();
    assert_eq!(result.kind, Kind::Completed, "{}", result.detail);
    assert_eq!(result.done, 10);
    assert_eq!(run.trace.writes.len(), 10);
    assert!(!run.trace.writes.iter().any(|(_, v)| v["eid"] == 6006));
    assert!(purchase_states(&purchase_rows(&run.path))
        .iter()
        .all(|s| s == "complete"));
}
#[tokio::test]
async fn purchase_unknown_ack_alias_and_next_day_never_replay_other_role_is_separate() {
    let run = purchase_run(
        PurchaseWorld::new("exchange"),
        exchange_options(),
        PurchaseFault::MissingAck,
        None,
    )
    .await;
    let rows = purchase_rows(&run.path);
    assert_eq!(run.trace.writes.len(), 1);
    assert_eq!(purchase_states(&rows), ["wire_entered"]);
    for now in [NOW, NOW + 86400] {
        let mut world = PurchaseWorld::new("exchange");
        world.now = now;
        let again = purchase_run(
            world,
            exchange_options(),
            PurchaseFault::None,
            Some((run.source.clone(), run.free.clone())),
        )
        .await;
        assert!(again.trace.writes.is_empty());
        assert_eq!(purchase_rows(&run.path), rows);
    }
    crate::economic::assert_combination_pending_original(&run.path, 7, "ns_300", true);
    crate::economic::assert_combination_pending_original(&run.path, 9, "ns_300", false);
    let mut world = PurchaseWorld::new("exchange");
    world.rid = 9;
    let other = purchase_run(
        world,
        exchange_options(),
        PurchaseFault::None,
        Some((run.source.clone(), run.free.clone())),
    )
    .await;
    assert_eq!(other.result.unwrap().kind, Kind::Completed);
    assert_eq!(purchase_rows(&run.path)[0], rows[0]);
}
#[tokio::test]
async fn purchase_wrong_stock_credit_debit_ack_role_day_source_and_gross_refund_keep_unknown() {
    for fault in [
        PurchaseFault::NoStock,
        PurchaseFault::NoReward,
        PurchaseFault::WrongDebit,
        PurchaseFault::WrongAck,
        PurchaseFault::GoldDipRefund,
        PurchaseFault::ForeignRole,
        PurchaseFault::Day,
        PurchaseFault::Source,
        PurchaseFault::DuplicateAck,
    ] {
        let run = purchase_run(
            PurchaseWorld::new("exchange"),
            exchange_options(),
            fault,
            None,
        )
        .await;
        assert_eq!(run.trace.writes.len(), 1, "{fault:?}");
        assert!(
            purchase_states(&purchase_rows(&run.path))
                .iter()
                .all(|s| s != "complete" && s != "not_sent"),
            "{fault:?}"
        );
    }
}
#[tokio::test]
async fn purchase_partial_wire_and_confirmed_prefix_unknown_retain_sql_rows() {
    for fault in [PurchaseFault::Partial, PurchaseFault::SecondUnknown] {
        let run = purchase_run(
            PurchaseWorld::new("exchange"),
            exchange_options(),
            fault,
            None,
        )
        .await;
        let states = purchase_states(&purchase_rows(&run.path));
        assert_eq!(
            states,
            if fault == PurchaseFault::Partial {
                vec!["wire_entered"]
            } else {
                vec!["complete", "wire_entered"]
            }
        );
        if fault == PurchaseFault::Partial {
            assert_eq!(run.trace.partial, [13407]);
        } else {
            assert_eq!(run.result.unwrap().done, 1);
        }
    }
}
#[tokio::test]
async fn purchase_preview_disabled_diamonds_reserve_and_changed_quote_send_no_mutation() {
    for (task, options, fault) in [
        (
            "exchange",
            json!({"dry_run":false,"auto":false,"items":""}),
            PurchaseFault::None,
        ),
        (
            "exchange",
            json!({"dry_run":true,"items":"9:3"}),
            PurchaseFault::None,
        ),
        (
            "exchange",
            json!({"dry_run":false,"items":"9:3","keep":"10450:100"}),
            PurchaseFault::None,
        ),
        (
            "exchange",
            json!({"dry_run":false,"items":"9:3"}),
            PurchaseFault::StalePrice,
        ),
        (
            "mallbuy_daily",
            json!({"dry_run":false,"allow_diamonds":false,"max_total":1}),
            PurchaseFault::None,
        ),
    ] {
        let run = purchase_run(PurchaseWorld::new(task), options, fault, None).await;
        assert!(run.trace.writes.is_empty());
        assert!(purchase_rows(&run.path).is_empty());
    }
}

#[tokio::test]
async fn purchase_daily25_diamond_uses_merchant_budget_and_native_limit() {
    let run = purchase_run(
        PurchaseWorld::new("mallbuy_daily"),
        json!({"dry_run":false,"allow_diamonds":true,"max_diamonds":25,"max_total":1}),
        PurchaseFault::None,
        None,
    )
    .await;
    let result = run.result.unwrap();
    assert_eq!(result.kind, Kind::Completed, "{}", result.detail);
    assert_eq!(result.done, 1);
    assert_eq!(run.trace.writes, vec![(13402, json!({"eid":1009,"num":1}))]);
    let db = Connection::open(&run.path).unwrap();
    let row: (String, u32, u32, String) = db
        .query_row(
            "SELECT category,reserved,spent,state FROM entries",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .unwrap();
    assert_eq!(row, ("merchant".into(), 25, 25, "confirmed".into()));
}
#[tokio::test]
async fn purchase_unlimited_arena_fragment_is_mirrored_once_per_native_week() {
    let options =
        json!({"dry_run":false,"allow_tokens":true,"allow_unlimited":true,"max_total":12});
    let run = purchase_run(
        PurchaseWorld::new("mallbuy"),
        options.clone(),
        PurchaseFault::None,
        None,
    )
    .await;
    assert_eq!(
        run.result.as_ref().unwrap().done,
        11,
        "{}",
        run.result.as_ref().unwrap().detail
    );
    assert_eq!(
        run.trace
            .writes
            .iter()
            .filter(|(_, v)| v["eid"] == 6006)
            .count(),
        1
    );
    let again = purchase_run(
        PurchaseWorld::new("mallbuy"),
        options,
        PurchaseFault::None,
        Some((run.source.clone(), run.free.clone())),
    )
    .await;
    assert_eq!(
        again
            .trace
            .writes
            .iter()
            .filter(|(_, v)| v["eid"] == 6006)
            .count(),
        0
    );
}

#[derive(Clone, Copy)]
enum WorkspaceLock {
    Intact,
    Missing,
    Replaced,
    Busy,
}

#[inline(never)]
fn local_purchase_run<'a>(
    root: &'a Path,
    account: &'a str,
    mut world: PurchaseWorld,
    fault: PurchaseFault,
    lock: WorkspaceLock,
) -> std::pin::Pin<Box<dyn std::future::Future<
    Output = (Result<crate::tasks::Batch, String>, PurchaseTrace),
> + 'a>> {
    Box::pin(async move {
        let source = root.join("legacy");
        let settings = root.join("settings.protected");
        let accounts = root.join("accounts.protected");
        let before = [fs::read(&settings).unwrap(), fs::read(&accounts).unwrap()];
        let (authority, actor, mut peer, started) =
            Box::pin(local_play_context_for(root, account, world.now, false)).await;
        let (service, execution, http) = authority.arena315_into_service().await;
        http.repeat_first_pending_for_fixture(1);
        let original_lock = source.join("unattended.lock");
        let mut held = None;
        match lock {
            WorkspaceLock::Intact => {}
            WorkspaceLock::Missing | WorkspaceLock::Replaced => {
                fs::rename(&original_lock, root.join("unattended.original.lock")).unwrap();
                if matches!(lock, WorkspaceLock::Replaced) {
                    fs::write(&original_lock, b"").unwrap();
                }
            }
            WorkspaceLock::Busy => {
                let file = fs::OpenOptions::new().read(true).write(true).open(&original_lock).unwrap();
                fs2::FileExt::try_lock_exclusive(&file).unwrap();
                held = Some(file);
            }
        }
        let task = world.task;
        let caller = async {
            let result = service.run_prepared_tasks_after_preparation(
                vec![task.into()], 7, 7, "ns_300".into(), execution,
                Some(service.operation_revision()),
            ).await;
            service.disconnect().await;
            result
        };
        let (batch, (), trace) = tokio::join!(
            Box::pin(caller),
            Box::pin(actor.run()),
            Box::pin(purchase_peer(&mut peer, &mut world, fault, started, &source)),
        );
        drop(held);
        if matches!(lock, WorkspaceLock::Intact) {
            assert_eq!(http.completed().0, 0);
        }
        assert_eq!([fs::read(settings).unwrap(), fs::read(accounts).unwrap()], before);
        assert!(!source.join("task_params.json").exists());
        assert_eq!(original_lock.exists(), !matches!(lock, WorkspaceLock::Missing));
        (batch, trace)
    })
}

#[tokio::test]
async fn purchase_local_workspace_exchange_confirms_and_reopens_unknown_without_replay() {
    for fault in [PurchaseFault::None, PurchaseFault::SecondUnknown] {
        let root = local_play_workspace("exchange", exchange_options());
        let path = root.path().join("legacy/diamond_spending.sqlite3");
        let (batch, trace) = local_purchase_run(root.path(), LOCAL_PLAY_ACCOUNTS[0],
            PurchaseWorld::new("exchange"), fault, WorkspaceLock::Intact).await;
        let batch = batch.unwrap();
        let row = &batch.results[0];
        let unknown = fault == PurchaseFault::SecondUnknown;
        assert_eq!(row.kind, if unknown { Kind::Pending } else { Kind::Completed }, "{}", row.detail);
        assert_eq!(row.done, if unknown { 1 } else { 2 });
        assert_eq!(trace.workspace_writes_locked, 2);
        assert_eq!(trace.writes, [(13407, json!({"type":9,"order":3,"buy_type":1,"num":2})),
                                  (16661, json!({"bid":993066,"aim":8,"num":2}))]);
        let rows = purchase_rows(&path);
        assert_eq!(purchase_states(&rows), ["complete", if unknown { "wire_entered" } else { "complete" }]);
        let receipt = serde_json::from_str::<Value>(&rows[0].1).unwrap();
        assert_eq!(receipt["before"]["plan"]["amount"], 20);
        assert_eq!(receipt["before"]["plan"]["quote"]["awards"]["14001"], 2);
        if unknown {
            assert!(crate::history::Verification::from_summary(row).unwrap().write_result_unknown);
            let original = fs::read(&path).unwrap();
            let mut next_day = PurchaseWorld::new("exchange");
            next_day.now += 86400;
            let (retry, trace) = local_purchase_run(root.path(), LOCAL_PLAY_ACCOUNTS[1],
                next_day, PurchaseFault::None, WorkspaceLock::Intact).await;
            let retry = retry.unwrap();
            assert_eq!(retry.results[0].kind, Kind::Pending);
            assert!(trace.writes.is_empty());
            assert!(!trace.commands.contains(&13403));
            assert_eq!(fs::read(&path).unwrap(), original);
        }
    }
}

#[tokio::test]
async fn purchase_local_workspace_weekly_default_preview_then_preserves_weekly_mirror() {
    let root = local_play_workspace("mallbuy", json!({"max_total":12}));
    let path = root.path().join("legacy/diamond_spending.sqlite3");
    let settings = Store::new(root.path().join("settings.protected"));
    let initial = settings.snapshot().unwrap();
    assert_eq!(initial.params["mallbuy"]["dry_run"], true);
    let (batch, trace) = local_purchase_run(root.path(), LOCAL_PLAY_ACCOUNTS[0],
        PurchaseWorld::new("mallbuy"), PurchaseFault::None, WorkspaceLock::Intact).await;
    assert_eq!(batch.unwrap().results[0].kind, Kind::Queried);
    assert!(trace.writes.is_empty());
    assert!(!path.exists());
    assert!(!root.path().join("legacy/mall_receipts").exists());
    let saved = settings.save_task(initial.revision.as_deref(), "mallbuy",
        json!({"dry_run":false,"allow_unlimited":true})).unwrap();
    assert_eq!(saved.params["mallbuy"]["dry_run"], false);
    let (batch, trace) = local_purchase_run(root.path(), LOCAL_PLAY_ACCOUNTS[0],
        PurchaseWorld::new("mallbuy"), PurchaseFault::None, WorkspaceLock::Intact).await;
    let batch = batch.unwrap();
    assert_eq!(batch.results[0].kind, Kind::Completed, "{}", batch.results[0].detail);
    assert_eq!(trace.workspace_writes_locked, 11);
    assert_eq!(trace.writes.iter().filter(|(_, row)| row["eid"] == 6006).count(), 1);
    let (batch, retry) = local_purchase_run(root.path(), LOCAL_PLAY_ACCOUNTS[1],
        PurchaseWorld::new("mallbuy"), PurchaseFault::None, WorkspaceLock::Intact).await;
    assert_eq!(batch.unwrap().results[0].kind, Kind::Completed);
    assert_eq!(retry.writes.iter().filter(|(_, row)| row["eid"] == 6006).count(), 0);
}

#[tokio::test]
async fn purchase_local_workspace_daily25_preserves_merchant_budget_and_ledger() {
    let root = local_play_workspace("mallbuy_daily",
        json!({"dry_run":false,"allow_diamonds":true,"max_diamonds":25,"max_total":1}));
    let path = root.path().join("legacy/diamond_spending.sqlite3");
    let (batch, trace) = local_purchase_run(root.path(), LOCAL_PLAY_ACCOUNTS[0],
        PurchaseWorld::new("mallbuy_daily"), PurchaseFault::None, WorkspaceLock::Intact).await;
    batch.unwrap();
    assert!(trace.writes.is_empty());
    assert!(purchase_rows(&path).is_empty());
    let settings = Store::new(root.path().join("settings.protected"));
    let saved = settings.snapshot().unwrap();
    let mut care = saved.care;
    care["spending"]["categories"]["merchant"] = json!(25);
    settings.save_care(saved.revision.as_deref(), None, care).unwrap();
    let (batch, trace) = local_purchase_run(root.path(), LOCAL_PLAY_ACCOUNTS[0],
        PurchaseWorld::new("mallbuy_daily"), PurchaseFault::None, WorkspaceLock::Intact).await;
    let batch = batch.unwrap();
    assert_eq!(batch.results[0].kind, Kind::Completed, "{}", batch.results[0].detail);
    assert_eq!(trace.workspace_writes_locked, 1);
    assert_eq!(trace.writes, [(13402, json!({"eid":1009,"num":1}))]);
    let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let row: (String, u32, u32, String) = db.query_row(
        "SELECT category,reserved,spent,state FROM entries", [],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
    ).unwrap();
    assert_eq!(row, ("merchant".into(), 25, 25, "confirmed".into()));
}

#[tokio::test]
async fn purchase_local_workspace_refuses_missing_replaced_or_busy_original_lock() {
    for lock in [WorkspaceLock::Missing, WorkspaceLock::Replaced, WorkspaceLock::Busy] {
        let root = local_play_workspace("exchange", exchange_options());
        let (batch, trace) = local_purchase_run(root.path(), LOCAL_PLAY_ACCOUNTS[0],
            PurchaseWorld::new("exchange"), PurchaseFault::None, lock).await;
        if let Ok(batch) = batch {
            assert_eq!(batch.results[0].kind, Kind::Failed);
        }
        assert!(trace.writes.is_empty());
        assert!(!root.path().join("legacy/diamond_spending.sqlite3").exists());
        assert!(!root.path().join("free-rewards-v1.sqlite3").exists());
    }
}
