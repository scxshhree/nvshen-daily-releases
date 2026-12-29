use super::super::{guildsecret_native_tests as guild, labyrinth_native_tests as maze};
use super::*;
use super::{home_progression_current as home, trial_training_current as trial};
use crate::battlepass::{self, Options as PassOptions, State as PassState};
use crate::login::service::account_origin30_tests::LobbyOrderactPeer;

pub(in crate::transport) fn options() -> [(&'static str, Value); 7] {
    [
        ("festival", json!({"max_claim":60,"dry_run":false})),
        (
            "orderact",
            json!({"claim":true,"submit_tasks":true,"max_claim":2,"dry_run":false}),
        ),
        (
            "battlepass",
            json!({"claim":true,"meme_only":true,"unlock_profitable":false,"max_claim":1,"dry_run":false}),
        ),
        (
            "labyrinth",
            json!({"advance":true,"claim_box":false,"max_rooms":8,"mora_bet":0,"dry_run":false}),
        ),
        ("trial", json!({"claim":true,"fight":false,"dry_run":false})),
        ("guildsecret", json!({"challenge":true,"max_actions":1})),
        (
            "yanfu",
            json!({"claim":true,"max_claim":1,"upgrade":true,"max_upgrades":1,"dry_run":false}),
        ),
    ]
}

async fn serve_activities(
    peer: &mut TcpStream,
    started: Instant,
    rid: u32,
    now: u32,
    wallet: &Value,
) -> Vec<Value> {
    let festival = World::new("generic", rid, now);
    let mut orderact = LobbyOrderactPeer::new();
    let rules = crate::home_progression::pass_rules().unwrap();
    let saved = options();
    let pass_options = PassOptions::parse(Some(&saved[2].1)).unwrap();
    let deadline = now + 3600;
    let mut pass = PassState::parse(
        29620,
        json!({
            "end_time":3600,"activity":80,"junior_status":1,"senior_status":0,
            "reward_list":[{"reward_id":1,"status1":0,"status2":0}],
        }),
        rules,
    )
    .unwrap();
    let mut pass_bag = vec![item(10500, 4999, 72005, 1000)];
    let mut pass_claimed = false;
    let mut terminal_bag_reads = 0;
    let mut reads = Vec::new();
    let mut writes = Vec::new();
    while let Some(request) = next(peer).await {
        let command = request.command;
        let values = decoded(&request);
        if !matches!(command, 28702 | 28704 | 29622) {
            assert_eq!(values, json!({}), "unexpected inputs for {command}");
        }
        reads.push(command);
        let time = now + started.elapsed().as_secs() as u32;
        let data = match command {
            1199 => json!({"time":time}),
            16601 => json!({"holiday_list":festival.events}),
            10924 => json!({"act_list":[{"id":617,"status":1,"int_args":[],"ext_args":[]}]}),
            28700 | 28703 | 28706 => orderact.state(command, &values),
            28702 | 28704 => {
                writes.push(command);
                orderact.write(command, &values)
            }
            10300 => {
                // Battlepass pins the current role during resource collection.
                peer.write_all(&frame(10302, (*wallet).clone()))
                    .await
                    .unwrap();
                continue;
            }
            10500..=10503 => json!({
                "volume":100,"open_times":0,
                "item_list":if command == 10500 { &pass_bag[..] } else { &[] },
            }),
            29620 => {
                let mut value = pass.value().clone();
                value["end_time"] = json!(deadline.saturating_sub(time));
                pass = PassState::parse(29620, value.clone(), rules).unwrap();
                value
            }
            29622 => {
                writes.push(command);
                assert!(!pass_claimed);
                let ready = pass.ready(rules, u64::from(time)).unwrap();
                let [action] = ready.as_slice() else {
                    panic!("expected one earned pass reward")
                };
                assert_eq!((action.command(), action.values()), (command, &values));
                let plan = battlepass::plan_claim(&pass, rules, &pass_options, 1, u64::from(time))
                    .unwrap()
                    .unwrap();
                pass = pass.expected_after(action, rules).unwrap();
                for (bid, amount) in plan.items {
                    assert!(rules.asset_field(bid).is_none());
                    if let Some(row) = pass_bag.iter_mut().find(|row| row["base_id"] == bid) {
                        row["quantity"] = json!(row["quantity"].as_u64().unwrap() + amount);
                    } else {
                        pass_bag.push(item(
                            10500,
                            5000 + pass_bag.len() as u32,
                            bid,
                            u32::try_from(amount).unwrap(),
                        ));
                    }
                }
                pass_claimed = true;
                json!({"flag":1,"msg":""})
            }
            _ => panic!("unexpected lobby activity request {command}"),
        };
        peer.write_all(&frame(command, native(command, data)))
            .await
            .unwrap();
        if command == 10503 && pass_claimed {
            terminal_bag_reads += 1;
            // The delivery proof and the final remaining-rewards read are distinct.
            if terminal_bag_reads == 2 {
                break;
            }
        }
    }
    assert!(reads.contains(&16601), "{reads:?}");
    assert_eq!(writes, [28702, 28704, 29622], "{reads:?}");
    assert_eq!(terminal_bag_reads, 2, "{reads:?}");
    assert_eq!(
        pass_bag.iter().find(|row| row["base_id"] == 72005).unwrap()["quantity"],
        1015
    );
    pass_bag
}

pub(in crate::transport) async fn serve(
    peer: &mut TcpStream,
    started: Instant,
    source: &Path,
    rid: u32,
    now: u32,
    wallet: Value,
) -> Value {
    serve_with_bag(peer, started, source, rid, now, wallet).await.0
}

pub(in crate::transport) async fn serve_with_bag(
    peer: &mut TcpStream,
    started: Instant,
    source: &Path,
    rid: u32,
    now: u32,
    wallet: Value,
) -> (Value, Vec<Value>) {
    let bag = serve_activities(peer, started, rid, now, &wallet).await;
    let (wallet, bag) = maze::lobby_labyrinth_peer(peer, started, rid, now, wallet, bag).await;
    let (wallet, bag) = trial::lobby_trial_peer(peer, started, rid, now, wallet, bag).await;
    let wallet = guild::lobby_guildsecret_peer(peer, started, source, rid, now, wallet, &bag).await;
    home::lobby_yanfu_peer(peer, started, source, rid, now, wallet, bag).await
}

pub(in crate::transport) fn assert_receipts(journal: &Path, free: &Path) {
    let rewards = rows(free);
    assert_eq!(rewards.iter().filter(|row| row.0 == "festival").count(), 0);
    assert_eq!(
        rewards
            .iter()
            .filter(|row| row.0 == "orderact")
            .map(|row| row.1.as_str())
            .collect::<Vec<_>>(),
        ["confirmed", "confirmed"]
    );
    let db = Connection::open_with_flags(journal, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let pass: (u32, String, u32) = db
        .query_row(
            "SELECT confirmed_claims, state, COUNT(*) FROM battlepass_runs",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap();
    assert_eq!(pass, (1, "confirmed".into(), 1));
    maze::assert_lobby_labyrinth_receipt(journal);
    trial::assert_lobby_trial_receipt(journal);
    guild::assert_lobby_guildsecret_receipts(journal);
    home::assert_lobby_yanfu_receipt(journal);
}

#[tokio::test]
async fn dungeon_lobby_local_workspace_runs_activity_and_progression_middle_in_order() {
    let saved_options = options();
    let root = local_play_workspace(saved_options[0].0, saved_options[0].1.clone());
    let settings_path = root.path().join("settings.protected");
    let settings = Store::new(settings_path.clone());
    let mut saved = settings.snapshot().unwrap();
    for (key, value) in saved_options
        .into_iter()
        .skip(1)
        .chain([("sign", json!({"dry_run":false}))])
    {
        saved = settings
            .save_task(saved.revision.as_deref(), key, value)
            .unwrap();
    }
    let source = settings.legacy_source().unwrap().unwrap();
    let free = root.path().join("free-rewards-v1.sqlite3");
    let journal = source.join("diamond_spending.sqlite3");
    let kept = [
        settings_path,
        root.path().join("accounts.protected"),
        source.join("unattended.lock"),
    ];
    let before = kept.each_ref().map(|p| fs::read(p).unwrap());
    let (authority, mut actor, mut peer, started) =
        Box::pin(local_play_context(root.path(), LOCAL_PLAY_ACCOUNTS[0], NOW)).await;
    let mut wallet = World::new("generic", 7, NOW).wallet;
    wallet["coin"] = json!(50_000);
    let mut bytes = frame(10302, wallet.clone());
    let packet =
        crate::transport::take_buffered_packet(&mut bytes, &actor.codec, &mut actor.sequence)
            .unwrap()
            .unwrap();
    actor.remember(packet).unwrap();
    let (service, execution, http) = authority.arena315_into_service().await;
    http.repeat_first_pending_for_fixture(1);
    let handle = tokio::spawn(actor.run());
    let ordered = [
        "festival",
        "orderact",
        "battlepass",
        "labyrinth",
        "trial",
        "guildsecret",
        "yanfu",
        "sign",
    ];
    let caller = async {
        let result = service
            .run_prepared_tasks(
                ordered.map(str::to_owned).to_vec(),
                7,
                7,
                "ns_300".into(),
                execution,
            )
            .await;
        service.disconnect().await;
        result
    };
    let server = async {
        let wallet = Box::pin(serve(&mut peer, started, &source, 7, NOW, wallet)).await;
        let mut sign = World::new("generic", 7, NOW);
        sign.wallet = wallet;
        let trace = peer_loop(&mut peer, &mut sign, Fault::None, started).await;
        assert_eq!(
            trace
                .writes
                .iter()
                .map(|(command, _)| *command)
                .collect::<Vec<_>>(),
            [14101]
        );
    };
    let (batch, ()) = tokio::join!(Box::pin(caller), Box::pin(server));
    handle.await.unwrap();
    assert_eq!(http.completed().0, 0);
    let batch = batch.unwrap();
    let outcomes = batch
        .results
        .iter()
        .map(|row| (row.task, &row.kind, row.done))
        .collect::<Vec<_>>();
    assert!(
        batch.remaining.is_empty() && batch.stop_reason.is_none(),
        "{:?}",
        batch.results
    );
    assert_eq!(
        outcomes,
        [
            ("festival", &Kind::Skipped, 0),
            ("orderact", &Kind::Completed, 2),
            ("battlepass", &Kind::Completed, 1),
            ("labyrinth", &Kind::Completed, 1),
            ("trial", &Kind::Completed, 1),
            ("guildsecret", &Kind::Completed, 2),
            ("yanfu", &Kind::Completed, 1),
            ("sign", &Kind::Completed, 1),
        ]
    );
    assert_eq!(batch.results[0].evidence[0]["closed"], true);
    assert!(batch.results[0]
        .evidence
        .iter()
        .any(|row| row["command"] == 16601 && row["confirmed"] == true));
    assert_receipts(&journal, &free);
    let db = Connection::open_with_flags(&journal, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    assert_eq!(
        db.query_row::<u32, _, _>("SELECT COUNT(*) FROM entries", [], |row| row.get(0))
            .unwrap(),
        0
    );
    assert!(batch.history_error.is_none());
    let history = crate::history::Store::new(&root.path().join("run-history-v1.sqlite3"))
        .list(&crate::history::Query {
            limit: 5,
            ..Default::default()
        })
        .unwrap();
    let [record] = history.rows.as_slice() else {
        panic!("expected one middle batch")
    };
    assert_eq!(Some(&record.id), batch.history_id.as_ref());
    assert_eq!(
        record
            .results
            .iter()
            .map(|r| r.task.as_str())
            .collect::<Vec<_>>(),
        ordered
    );
    assert!(record.remaining.is_empty() && record.verification.is_empty());
    assert_eq!(kept.each_ref().map(|p| fs::read(p).unwrap()), before);
    assert!(!source.join("task_params.json").exists());
}
