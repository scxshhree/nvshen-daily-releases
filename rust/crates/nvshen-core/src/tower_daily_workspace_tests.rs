use super::*;
use crate::{
    accounts::{Binding, NewAccount, Store as AccountStore},
    free_rewards::Kind,
    login::{
        gateway::Role,
        service::recruit_read_admission::{fixture::Authority, Purpose},
        Channel,
    },
    run_scope::Constraints,
};
use std::{fs, path::Path};

const ORIGINAL: &str = "tower-original";
const ALIAS: &str = "tower-alias";

#[derive(Clone, Copy)]
enum Entry {
    Daily,
    Manual,
}

#[tokio::test]
async fn manual_daily_local_tower_holds_original_lock_and_confirms_two_free_sweeps() {
    Box::pin(workspace_run(false)).await;
}

#[tokio::test]
async fn manual_daily_local_tower_disconnect_retains_attempt_and_blocks_next_day_alias() {
    Box::pin(workspace_run(true)).await;
}

fn workspace(root: &Path, allow_paid: bool, entry: Entry) -> (Store, AccountStore) {
    let settings = Store::new(root.join("settings.protected"));
    let saved = settings.create_local_workspace(None).unwrap();
    let mut options = json!({"times":3,"max_buy":1,"daily_only":true,"sweep_to":0,"dry_run":false});
    if allow_paid {
        options["allow_local_paid"] = json!(true);
    }
    let saved = settings
        .save_task(saved.revision.as_deref(), "tower", options)
        .unwrap();
    if matches!(entry, Entry::Daily) {
        settings
            .inject_external_change_for_test(saved.revision.as_deref(), |doc| {
                doc["params"]["actchain"] = json!({
                    "retry_keys":["tower"],"claim_passes":false,"claim_festival":false
                });
            })
            .unwrap();
    }
    (settings, bound_accounts(root))
}

fn bound_accounts(root: &Path) -> AccountStore {
    let accounts = AccountStore::new(root.join("accounts.protected"));
    let binding = Binding {
        rid: 7,
        server_id: "ns_300".into(),
        name: "Fixture".into(),
    };
    let mut saved = accounts.snapshot().unwrap();
    for account in [ORIGINAL, ALIAS] {
        let mut entry =
            NewAccount::temporary(account.into(), "synthetic-password".into(), Channel::Gjx);
        entry.binding = Some(binding.clone());
        saved = accounts.add(saved.revision.as_deref(), entry).unwrap();
    }
    accounts
}

fn save_budget(settings: &Store, identity: Option<&str>, day_limit: u32, tower_limit: u32) {
    let mut budget = crate::care::defaults();
    budget["spending"]["day_limit"] = json!(day_limit);
    budget["spending"]["categories"]["tower"] = json!(tower_limit);
    settings
        .save_care(
            settings.snapshot().unwrap().revision.as_deref(),
            identity,
            budget,
        )
        .unwrap();
}

async fn workspace_run(unknown: bool) {
    let root = tempfile::tempdir().unwrap();
    let (settings, accounts) = workspace(root.path(), false, Entry::Daily);
    let settings_path = root.path().join("settings.protected");
    let accounts_path = root.path().join("accounts.protected");
    let settings_before = fs::read(&settings_path).unwrap();
    let accounts_before = fs::read(&accounts_path).unwrap();
    let lock = root.path().join("legacy/unattended.lock");
    let retained_lock = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(&lock)
        .unwrap();
    let lock_before = fs::read(&lock).unwrap();
    let (batch, mutations) = Box::pin(run_workspace(
        root.path(),
        &settings,
        &accounts,
        ORIGINAL,
        NOW as u32,
        Entry::Daily,
        unknown.then_some(11324),
    ))
    .await;
    let tower = batch
        .results
        .iter()
        .find(|result| result.task == "tower")
        .unwrap();
    let expected = if unknown {
        vec![11324]
    } else {
        vec![11324, 11324]
    };
    assert_eq!(mutations, expected, "{:?}", tower.detail);
    assert_eq!(
        tower.kind,
        if unknown {
            Kind::Pending
        } else {
            Kind::Deferred
        },
        "{}",
        tower.detail
    );
    assert_eq!(tower.done, if unknown { 0 } else { 2 });
    let path = root.path().join("legacy/diamond_spending.sqlite3");
    let db =
        rusqlite::Connection::open_with_flags(&path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .unwrap();
    let states: Vec<String> = db
        .prepare("SELECT state FROM tower_sweeps ORDER BY rowid")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(
        states,
        if unknown {
            vec!["attempted"]
        } else {
            vec!["confirmed"; 2]
        }
    );
    let spending: u32 = db
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE name IN ('entries','tower_first_buys')",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(spending, 0);
    drop(db);

    if unknown {
        let before = fs::read(&path).unwrap();
        let (retry, mutations) = Box::pin(run_workspace(
            root.path(),
            &settings,
            &accounts,
            ALIAS,
            NOW as u32 + 86400,
            Entry::Daily,
            None,
        ))
        .await;
        assert!(mutations.is_empty());
        assert!(retry.remaining.iter().any(|key| key == "tower"));
        assert_eq!(fs::read(&path).unwrap(), before);
    }
    fs2::FileExt::try_lock_exclusive(&retained_lock).unwrap();
    assert!(fs2::FileExt::try_lock_shared(&fs::File::open(&lock).unwrap()).is_err());
    fs2::FileExt::unlock(&retained_lock).unwrap();
    assert_eq!(fs::read(&lock).unwrap(), lock_before);
    assert_eq!(fs::read(settings_path).unwrap(), settings_before);
    assert_eq!(fs::read(accounts_path).unwrap(), accounts_before);
}

#[tokio::test]
async fn tower_local_workspace_public_task_confirms_only_first_twenty_after_free_sweeps() {
    Box::pin(workspace_paid_run(Entry::Manual, false)).await;
}

#[tokio::test]
async fn tower_local_workspace_public_task_lost_purchase_reply_blocks_next_day_role_alias() {
    Box::pin(workspace_paid_run(Entry::Manual, true)).await;
}

#[tokio::test]
async fn manual_daily_local_tower_stops_after_free_sweeps() {
    Box::pin(workspace_paid_run(Entry::Daily, false)).await;
}

#[tokio::test]
async fn tower_legacy_sparse_public_task_confirms_first_twenty_after_free_sweeps() {
    Box::pin(sparse_legacy_paid_run(Entry::Manual, false)).await;
}

#[tokio::test]
async fn tower_legacy_sparse_public_task_lost_purchase_reply_blocks_next_day_role_alias() {
    Box::pin(sparse_legacy_paid_run(Entry::Manual, true)).await;
}

#[tokio::test]
async fn manual_daily_tower_legacy_sparse_stops_after_free_sweeps() {
    Box::pin(sparse_legacy_paid_run(Entry::Daily, false)).await;
}

async fn sparse_legacy_paid_run(entry: Entry, unknown: bool) {
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("legacy");
    fs::create_dir(&source).unwrap();
    fs::write(source.join("unattended.lock"), b"original caretaker lock").unwrap();
    let params_path = source.join("task_params.json");
    let mut params = json!({"tower":{"mode":"sweep","sweep_to":0}});
    if matches!(entry, Entry::Daily) {
        params["actchain"] = json!({
            "retry_keys":["tower"],"claim_passes":false,"claim_festival":false
        });
    }
    let params = serde_json::to_vec(&params).unwrap();
    fs::write(&params_path, &params).unwrap();
    let care_path = source.join("unattended_settings.json");
    let mut care = crate::care::defaults();
    care["spending"]["categories"]["tower"] = json!(0);
    let mut profile = care.clone();
    profile.as_object_mut().unwrap().remove("roles");
    profile["spending"]["day_limit"] = json!(20);
    profile["spending"]["categories"]["tower"] = json!(20);
    for account in [ORIGINAL, ALIAS] {
        let identity = crate::spending::identity(account, "gjx", 7, "ns_300").unwrap();
        care["roles"][identity.as_str()] = profile.clone();
    }
    let care = serde_json::to_vec(&care).unwrap();
    fs::write(&care_path, &care).unwrap();
    let settings = Store::new(root.path().join("settings.protected"));
    settings.import_folder(None, &source).unwrap();
    let accounts = bound_accounts(root.path());
    Box::pin(paid_run(root.path(), &settings, &accounts, entry, unknown)).await;
    assert_eq!(fs::read(params_path).unwrap(), params);
    assert_eq!(fs::read(care_path).unwrap(), care);
}

async fn workspace_paid_run(entry: Entry, unknown: bool) {
    let root = tempfile::tempdir().unwrap();
    let (settings, accounts) = workspace(root.path(), true, entry);
    save_budget(&settings, None, 20, 0);
    for account in [ORIGINAL, ALIAS] {
        let identity = crate::spending::identity(account, "gjx", 7, "ns_300").unwrap();
        save_budget(&settings, Some(&identity), 20, 20);
    }
    Box::pin(paid_run(root.path(), &settings, &accounts, entry, unknown)).await;
    assert!(!root.path().join("legacy/task_params.json").exists());
    assert!(!root.path().join("legacy/unattended_settings.json").exists());
}

async fn paid_run(
    root: &Path,
    settings: &Store,
    accounts: &AccountStore,
    entry: Entry,
    unknown: bool,
) {
    let settings_path = root.join("settings.protected");
    let accounts_path = root.join("accounts.protected");
    let lock = root.join("legacy/unattended.lock");
    let before = [&settings_path, &accounts_path, &lock].map(|path| fs::read(path).unwrap());

    let (batch, commands) = Box::pin(run_workspace(
        root,
        settings,
        accounts,
        ORIGINAL,
        NOW as u32,
        entry,
        unknown.then_some(11321),
    ))
    .await;
    let tower = batch
        .results
        .iter()
        .find(|row| row.task == "tower")
        .unwrap();
    if matches!(entry, Entry::Daily) {
        assert_eq!(tower.kind, Kind::Deferred);
        assert_eq!(tower.done, 2);
        assert_eq!(commands, [11324, 11324]);
        let db = rusqlite::Connection::open_with_flags(root.join("legacy/diamond_spending.sqlite3"), rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        assert_eq!(db.query_row("SELECT COUNT(*) FROM sqlite_master WHERE name IN ('entries','tower_first_buys')", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
        return;
    }
    if unknown {
        assert!(
            matches!(tower.kind, Kind::Pending | Kind::Failed),
            "{}",
            tower.detail
        );
        assert_eq!(tower.done, 2);
        assert_eq!(commands, [11324, 11324, 11321]);
    } else {
        assert_eq!(tower.kind, Kind::Completed, "{}; commands={commands:?}", tower.detail);
        assert_eq!(tower.done, 3);
        let mut expected = vec![11324, 11324, 11321, 11324];
        if matches!(entry, Entry::Daily) {
            expected.push(10406);
        }
        assert_eq!(commands, expected);
    }
    let path = root.join("legacy/diamond_spending.sqlite3");
    let db =
        rusqlite::Connection::open_with_flags(&path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .unwrap();
    let entries: Vec<(String, i64, Option<i64>, String, String)> = db
        .prepare(
            "SELECT e.category,e.reserved,e.spent,e.state,a.state FROM tower_first_buys a
             JOIN tower_funding_links l ON l.action_id=a.id JOIN entries e ON e.id=l.debit_id",
        )
        .unwrap()
        .query_map([], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
            ))
        })
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    let states = if unknown {
        (None, "pending", "attempted")
    } else {
        (Some(20), "confirmed", "confirmed")
    };
    assert_eq!(
        entries,
        [(
            "tower".to_owned(),
            20,
            states.0,
            states.1.to_owned(),
            states.2.to_owned()
        )]
    );
    assert_eq!(
        db.query_row("SELECT COUNT(*) FROM entries", [], |row| row
            .get::<_, u32>(0))
            .unwrap(),
        1
    );
    assert_eq!(
        db.query_row(
            "SELECT COUNT(*) FROM tower_sweeps WHERE state='confirmed'",
            [],
            |row| row.get::<_, usize>(0),
        )
        .unwrap(),
        tower.done
    );
    drop(db);
    if unknown {
        let journal = fs::read(&path).unwrap();
        let (retry, commands) = Box::pin(run_workspace(
            root,
            settings,
            accounts,
            ALIAS,
            NOW as u32 + 86400,
            entry,
            None,
        ))
        .await;
        let tower = retry
            .results
            .iter()
            .find(|row| row.task == "tower")
            .unwrap();
        assert!(
            matches!(tower.kind, Kind::Pending | Kind::Failed),
            "{}",
            tower.detail
        );
        assert_eq!(tower.done, 0);
        assert!(commands.is_empty(), "{commands:?}: {}", tower.detail);
        assert_eq!(fs::read(&path).unwrap(), journal);
    }
    assert_eq!(
        [&settings_path, &accounts_path, &lock].map(|path| fs::read(path).unwrap()),
        before
    );
}

#[tokio::test]
async fn tower_local_workspace_public_task_requires_opt_in_and_explicit_sufficient_role_budget() {
    for case in ["disabled", "no_budget", "role_zero", "day_short"] {
        let root = tempfile::tempdir().unwrap();
        let (settings, accounts) = workspace(root.path(), case != "disabled", Entry::Manual);
        if case != "no_budget" {
            save_budget(
                &settings,
                None,
                if case == "day_short" { 19 } else { 20 },
                20,
            );
        }
        if case == "role_zero" {
            let identity = crate::spending::identity(ORIGINAL, "gjx", 7, "ns_300").unwrap();
            save_budget(&settings, Some(&identity), 20, 0);
        }
        let (batch, commands) = Box::pin(run_workspace(
            root.path(),
            &settings,
            &accounts,
            ORIGINAL,
            NOW as u32,
            Entry::Manual,
            None,
        ))
        .await;
        let tower = batch
            .results
            .iter()
            .find(|row| row.task == "tower")
            .unwrap();
        assert_eq!(tower.kind, Kind::Deferred, "{case}: {}", tower.detail);
        assert_eq!(tower.done, 2, "{case}");
        assert_eq!(commands, [11324, 11324], "{case}");
        let db = rusqlite::Connection::open_with_flags(
            root.path().join("legacy/diamond_spending.sqlite3"),
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
        .unwrap();
        let paid: u32 = db
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE name IN ('entries','tower_first_buys')",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(paid, 0, "{case}");
    }
}

async fn run_workspace(
    root: &Path,
    settings: &Store,
    accounts: &AccountStore,
    account: &str,
    now: u32,
    entry: Entry,
    lost_reply: Option<u16>,
) -> (crate::tasks::Batch, Vec<u16>) {
    let admission = ExecutionAdmission::load(
        settings,
        settings.snapshot().unwrap().revision.as_deref(),
        &root.join("free-rewards-v1.sqlite3"),
    )
    .unwrap();
    let snapshot = accounts.snapshot().unwrap();
    let id = &snapshot
        .accounts
        .iter()
        .find(|entry| entry.account == account)
        .unwrap()
        .id;
    let selection = accounts
        .select_batch(snapshot.revision.as_deref(), std::slice::from_ref(id))
        .unwrap();
    let guard = selection.guard_for(id).unwrap().unwrap();
    let (session, mut actor, mut peer, scope, _) =
        close_diagnostic_tests::seeded_actor274(7, now).await;
    actor.heartbeat_interval = Duration::from_secs(600);
    let native = actor.native_clock.as_ref().unwrap();
    let started = native.sampled_at_for_test();
    let clock = native.observation(session.scope_nonce()).unwrap();
    let role = Role {
        rid: 7,
        server_id: "ns_300".into(),
        name: "Fixture".into(),
        level: 80,
    };
    let authority = Box::pin(Authority::selected_account274(
        &root.join("leases"),
        session,
        scope,
        clock,
        Constraints::role_day(),
        admission,
        guard,
        match entry {
            Entry::Daily => Purpose::Daily,
            Entry::Manual => Purpose::Manual,
        },
        role,
        account,
    ))
    .await;
    let (service, admission, http) = authority.arena315_into_service().await;
    http.repeat_first_pending_for_fixture(2);
    peer.write_all(&wallet(State::default())).await.unwrap();
    tokio::time::timeout(Duration::from_secs(8), actor.stream.readable())
        .await
        .unwrap()
        .unwrap();
    actor.drain_scope_input().unwrap();
    let lock = root.join("legacy/unattended.lock");
    let run = async {
        let batch = match entry {
            Entry::Daily => {
                service
                    .run_manual_daily(7, 7, "ns_300".into(), admission, false)
                    .await
            }
            Entry::Manual => {
                service
                    .run_prepared_tasks(vec!["tower".into()], 7, 7, "ns_300".into(), admission)
                    .await
            }
        };
        service.disconnect().await;
        batch
    };
    let (batch, (), mutations) = tokio::join!(
        Box::pin(run),
        Box::pin(actor.run()),
        Box::pin(tower_peer(peer, &lock, started, now, lost_reply, matches!(entry, Entry::Manual))),
    );
    (batch.unwrap(), mutations)
}

async fn tower_peer(
    mut peer: TcpStream,
    lock: &Path,
    started: Instant,
    now: u32,
    lost_reply: Option<u16>,
    push_balance: bool,
) -> Vec<u16> {
    let codec = Codec::bundled().unwrap();
    let mut state = State {
        accept_time: now,
        ..State::default()
    };
    let mut submitted = false;
    let mut mutations = Vec::new();
    while let Ok((command, body)) = tokio::time::timeout(Duration::from_secs(30), wire(&mut peer))
        .await
        .expect("fixture client must close")
    {
        let reply = match command {
            1197 => continue,
            1199 => frame(
                1199,
                json!({"time":u64::from(now) + started.elapsed().as_secs()}),
            ),
            10300 => {
                assert!(!push_balance || state.bought == 0, "a post-buy balance was already pushed");
                wallet(state)
            }
            10400 => {
                let quest_list = crate::tasks::daily_task_ids().into_iter().map(|id| {
                    if id == 90012 {
                        json!({"id":id,"finish":if submitted { 2 } else { u8::from(state.daily==3) },"accept_time":now,"progress":[
                            {"id":1,"finish":0,"target":0,"target_val":3,"value":state.daily,"ext_data":[]}
                        ]})
                    } else {
                        json!({"id":id,"finish":2,"accept_time":now,"progress":[]})
                    }
                }).collect::<Vec<_>>();
                frame(10400, json!({"quest_list":quest_list}))
            }
            10406 => {
                assert_eq!(body, codec.encode(command, &json!({"id":90012})).unwrap());
                assert_eq!(state.daily, 3);
                assert!(!submitted);
                submitted = true;
                mutations.push(command);
                frame(command, json!({"flag":1,"id":90012,"msg":""}))
            }
            11320 => quota(state),
            20030 => frame(20030, json!({"is_in_combat":0})),
            20300 => frame(
                20300,
                json!({
                    "activity_box":([25,50,75,100].map(|activity|json!({"activity":activity})))
                }),
            ),
            11324 | 11321 => {
                let competing = fs::OpenOptions::new()
                    .read(true)
                    .write(true)
                    .open(lock)
                    .unwrap();
                assert!(fs2::FileExt::try_lock_exclusive(&competing).is_err());
                if command == 11324 {
                    assert_eq!(
                        body,
                        codec
                            .encode(command, &json!({"tower":state.floor}))
                            .unwrap()
                    );
                    assert!(state.count > 0);
                    state.count -= 1;
                    state.daily += 1;
                } else {
                    assert!(body.is_empty());
                    assert_eq!((state.count, state.bought, state.daily), (0, 0, 2));
                    state.count = 1;
                    state.bought = 1;
                    state.gold -= 20;
                }
                mutations.push(command);
                if lost_reply == Some(command) {
                    break;
                }
                let mut response = frame(
                    command,
                    json!({"result":1,"msg":"","count":state.count,"buy_count":state.bought}),
                );
                if push_balance && command == 11321 {
                    response.extend(frame(10305, json!({"assets":[{"label":3,"val":state.gold}]})));
                }
                response
            }
            _ => panic!("unexpected Tower command {command}"),
        };
        peer.write_all(&reply).await.unwrap();
    }
    mutations
}
