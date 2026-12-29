use super::*;

async fn ruins_fixture(rows: Value, rid: u32, shared: Option<PathBuf>, epoch: u32) -> Fixture {
    let root = tempfile::tempdir().unwrap();
    let source = shared.unwrap_or_else(|| root.path().join("legacy"));
    if !source.exists() {
        fs::create_dir(&source).unwrap();
        fs::write(
            source.join("task_params.json"),
            serde_json::to_vec(&rows).unwrap(),
        )
        .unwrap();
        fs::write(source.join("unattended.lock"), b"").unwrap();
    }
    let settings = Store::new(root.path().join("settings.protected"));
    settings.import_folder(None, &source).unwrap();
    let folder = root.path().join("accounts");
    fs::create_dir(&folder).unwrap();
    let accounts = folder.join("accounts.protected");
    let store = AccountStore::new(accounts.clone());
    let mut row = NewAccount::temporary(
        "recruit71".into(),
        "synthetic-password".into(),
        Channel::Gjx,
    );
    row.binding = Some(Binding {
        rid,
        server_id: "ns_300".into(),
        name: "Fixture".into(),
    });
    let saved = store.add(None, row).unwrap();
    let id = saved.accounts[0].id.clone();
    let selection = store
        .select_batch(saved.revision.as_deref(), &[id.clone()])
        .unwrap();
    let guard = selection.guard_for(&id).unwrap().unwrap();
    let saved = settings.snapshot().unwrap();
    let execution = ExecutionAdmission::load(
        &settings,
        saved.revision.as_deref(),
        &root.path().join("free-rewards-v1.sqlite3"),
    )
    .unwrap();
    let (session, mut actor, peer, scope, _) =
        crate::transport::close_diagnostic_tests::seeded_actor274(rid, epoch).await;
    actor.heartbeat_interval = Duration::from_secs(600);
    let native_started = actor.native_clock.as_ref().unwrap().sampled_at_for_test();
    let clock = actor
        .native_clock
        .as_ref()
        .unwrap()
        .observation(session.scope_nonce())
        .unwrap();
    let role = crate::login::gateway::Role {
        rid,
        server_id: "ns_300".into(),
        name: "Fixture".into(),
        level: 80,
    };
    let authority = Authority::selected_role274(
        &root.path().join("leases"),
        session,
        scope,
        clock,
        Constraints::role_day(),
        execution,
        guard,
        Purpose::Manual,
        role,
    )
    .await;
    Fixture {
        root,
        source,
        accounts,
        settings,
        authority,
        actor: Some(actor),
        peer: Some(peer),
        native_started,
    }
}

#[inline(never)]
fn run_ruins(
    fixture: Fixture,
    world: HeavenWorld,
    fault: HeavenFault,
    keys: Vec<String>,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = HeavenRun>>> {
    Box::pin(run_ruins_inner(fixture, world, fault, keys))
}
async fn run_ruins_inner(
    fixture: Fixture,
    mut world: HeavenWorld,
    fault: HeavenFault,
    keys: Vec<String>,
) -> HeavenRun {
    let Fixture {
        root,
        source,
        accounts: _,
        settings,
        authority,
        actor,
        peer,
        native_started,
    } = fixture;
    let (service, execution, http) = authority.arena315_into_service().await;
    http.repeat_first_pending_for_fixture(1);
    let mut peer = peer.unwrap();
    let rid = world.rid;
    let work = async {
        assert!(service
            .run_tasks(
                keys.clone(),
                7,
                rid,
                "ns_300".into(),
                execution.reward_admission().clone()
            )
            .await
            .is_err());
        let result = service
            .run_prepared_tasks(keys, 7, rid, "ns_300".into(), execution)
            .await;
        service.disconnect().await;
        result
    };
    let (batch, (), trace) = tokio::join!(
        Box::pin(work),
        actor.unwrap().run(),
        Box::pin(heaven_peer(&mut peer, &mut world, fault, native_started))
    );
    let _ = http.completed();
    HeavenRun {
        batch,
        trace,
        root,
        source,
        settings,
    }
}
fn ruins_rows(options: Value) -> Value {
    json!({"heaven":{"claim":false,"claim_progress":false,"free_draw":false,"sweep":false,"max_claim":0,"max_draw":0,"max_sweep":0},"heavenruins":options})
}
fn only_ruins(phase: &str) -> Value {
    let mut value = only_heaven(phase);
    value["claim_award"] = json!(phase == "chapter");
    value["claim"] = json!(false);
    value
}

#[tokio::test]
async fn ruins_all_four_actual_branches_use_original_route_row_and_same_heaven_table() {
    let mut options = heaven_options();
    options["claim_award"] = json!(true);
    options["claim"] = json!(false);
    let rows = ruins_rows(options.clone());
    let fixture = ruins_fixture(rows, 7, None, NOW).await;
    let config = fs::read(fixture.source.join("task_params.json")).unwrap();
    let saved = fs::read(fixture.root.path().join("settings.protected")).unwrap();
    let run = run_ruins(
        fixture,
        HeavenWorld::new(7),
        HeavenFault::None,
        vec!["heavenruins".into()],
    )
    .await;
    let batch = run.batch.unwrap();
    assert_eq!(batch.results[0].task, "heavenruins");
    assert_eq!(batch.results[0].kind, Kind::Completed);
    assert_eq!(batch.results[0].done, 7);
    assert_eq!(
        run.trace.writes.iter().map(|r| r.0).collect::<Vec<_>>(),
        vec![25215, 25231, 25231, 25217, 25217, 25208, 25208]
    );
    let records = heaven_rows(&run.source.join("diamond_spending.sqlite3"));
    assert_eq!(records.len(), 7);
    assert!(records.iter().all(|r| r["state"] == "complete"
        && r["before"]["schema"] == 2
        && r["before"]["route"] == "ruins"
        && r["before"]["options"] == options
        && r["before"]["source"]["route"] == "heavenruins"
        && r["before"]["source"]["source"]["heavenruins"] == options));
    let db = Connection::open(run.source.join("diamond_spending.sqlite3")).unwrap();
    assert_eq!(
        db.query_row::<u32, _, _>("SELECT COUNT(*) FROM entries", [], |r| r.get(0))
            .unwrap(),
        0
    );
    assert_eq!(
        db.query_row::<u32, _, _>(
            "SELECT COUNT(*) FROM sqlite_master WHERE name='heavenruins_attempts_v1'",
            [],
            |r| r.get(0)
        )
        .unwrap(),
        0
    );
    assert_eq!(
        fs::read(run.source.join("task_params.json")).unwrap(),
        config
    );
    assert_eq!(
        fs::read(run.root.path().join("settings.protected")).unwrap(),
        saved
    );
}
#[tokio::test]
async fn ruins_claim_award_false_does_not_borrow_true_heaven_claim_or_rewrite_either_saved_row() {
    let options = json!({"claim":true,"claim_award":false,"claim_progress":false,"free_draw":false,"sweep":false,"max_claim":0,"max_draw":0,"max_sweep":0,"hidden":[false,0],"unknown":[]});
    let rows = ruins_rows(options.clone());
    let fixture = ruins_fixture(rows, 7, None, NOW).await;
    let config = fs::read(fixture.source.join("task_params.json")).unwrap();
    let protected = fs::read(fixture.root.path().join("settings.protected")).unwrap();
    let run = run_ruins(
        fixture,
        HeavenWorld::new(7),
        HeavenFault::None,
        vec!["heavenruins".into()],
    )
    .await;
    assert_eq!(run.batch.unwrap().results[0].done, 0);
    assert!(run.trace.writes.is_empty());
    assert!(!run.source.join("diamond_spending.sqlite3").exists());
    assert_eq!(
        fs::read(run.source.join("task_params.json")).unwrap(),
        config
    );
    assert_eq!(
        fs::read(run.root.path().join("settings.protected")).unwrap(),
        protected
    );
}
#[tokio::test]
async fn ruins_preview_and_zero_caps_keep_native_writer_closed() {
    for options in [
        json!({"dry_run":true,"do_challenge":true,"buy_count":true,"claim_award":true}),
        json!({"claim_award":true,"claim_progress":true,"free_draw":true,"sweep":true,"max_claim":0,"max_draw":0,"max_sweep":0}),
    ] {
        let run = run_ruins(
            ruins_fixture(ruins_rows(options), 7, None, NOW).await,
            HeavenWorld::new(7),
            HeavenFault::None,
            vec!["heavenruins".into()],
        )
        .await;
        assert_eq!(run.batch.unwrap().results[0].done, 0);
        assert!(run.trace.writes.is_empty());
        assert!(!run.source.join("diamond_spending.sqlite3").exists());
    }
}
#[tokio::test]
async fn ruins_unknown_blocks_other_heaven_route_across_restart_day_and_account_alias() {
    for first in ["heavenruins", "heaven"] {
        let mut rows = ruins_rows(only_ruins("sweep"));
        rows["heaven"] = only_heaven("sweep");
        let prior = run_ruins(
            ruins_fixture(rows, 7, None, NOW).await,
            HeavenWorld::new(7),
            HeavenFault::MissingAck,
            vec![first.into()],
        )
        .await;
        assert_eq!(prior.batch.unwrap().results[0].kind, Kind::Pending);
        let original = heaven_rows(&prior.source.join("diamond_spending.sqlite3"));
        assert_eq!(original.len(), 1);
        let alias = crate::spending::identity("ruins-other-alias", "other", 7, "ns_300").unwrap();
        assert!(crate::economic::Journal::for_role(
            &prior.source.join("diamond_spending.sqlite3"),
            &alias,
            7,
            "ns_300"
        )
        .unwrap()
        .heaven_pending()
        .unwrap());
        let mut world = HeavenWorld::new(7);
        world.now = NOW + 86400;
        let second = if first == "heaven" {
            "heavenruins"
        } else {
            "heaven"
        };
        let retry = run_ruins(
            ruins_fixture(json!({}), 7, Some(prior.source.clone()), NOW + 86400).await,
            world,
            HeavenFault::None,
            vec![second.into()],
        )
        .await;
        assert_eq!(retry.batch.unwrap().results[0].kind, Kind::Pending);
        assert!(retry.trace.commands.is_empty());
        assert_eq!(
            heaven_rows(&prior.source.join("diamond_spending.sqlite3")),
            original
        );
    }
}
#[tokio::test]
async fn ruins_mixed_entry_keeps_old_schema1_record_exact_and_routes_new_schema2_independently() {
    let mut rows = ruins_rows(only_ruins("sweep"));
    rows["heaven"] = only_heaven("chapter");
    let run = run_ruins(
        ruins_fixture(rows, 7, None, NOW).await,
        HeavenWorld::new(7),
        HeavenFault::None,
        vec!["heaven".into(), "heavenruins".into()],
    )
    .await;
    let batch = run.batch.unwrap();
    assert_eq!(batch.results.len(), 2);
    assert!(batch
        .results
        .iter()
        .all(|r| r.kind == Kind::Completed && r.done == 1));
    let records = heaven_rows(&run.source.join("diamond_spending.sqlite3"));
    assert_eq!(records.len(), 2);
    assert_eq!(records[0]["before"]["schema"], 1);
    assert!(records[0]["before"].get("route").is_none());
    assert!(records[0]["before"]["source"].get("route").is_none());
    assert_eq!(records[1]["before"]["schema"], 2);
    assert_eq!(records[1]["before"]["route"], "ruins");
    let original = fs::read(run.source.join("diamond_spending.sqlite3")).unwrap();
    let id = crate::spending::identity("recruit71", Channel::Gjx.id(), 7, "ns_300").unwrap();
    assert!(!crate::economic::Journal::for_role(
        &run.source.join("diamond_spending.sqlite3"),
        &id,
        7,
        "ns_300"
    )
    .unwrap()
    .heaven_pending()
    .unwrap());
    assert_eq!(
        fs::read(run.source.join("diamond_spending.sqlite3")).unwrap(),
        original
    );
}
#[tokio::test]
async fn ruins_schema2_rejects_route_splicing_without_mutating_original_records() {
    let run = run_ruins(
        ruins_fixture(ruins_rows(only_ruins("sweep")), 7, None, NOW).await,
        HeavenWorld::new(7),
        HeavenFault::None,
        vec!["heavenruins".into()],
    )
    .await;
    assert_eq!(run.batch.unwrap().results[0].done, 1);
    let path = run.source.join("diamond_spending.sqlite3");
    let original = heaven_rows(&path)[0].clone();
    for variant in [0, 1, 2] {
        let mut row = original.clone();
        if variant == 0 {
            row["before"]["schema"] = json!(1);
        } else if variant == 1 {
            row["before"]["route"] = json!("heaven");
        } else {
            row["before"]["source"]["source"]["route"] = json!("heaven");
        }
        let db = Connection::open(&path).unwrap();
        let raw = serde_json::to_string(&row).unwrap();
        db.execute("UPDATE heaven_attempts_v1 SET record_json=?", [&raw])
            .unwrap();
        drop(db);
        let id = crate::spending::identity("recruit71", Channel::Gjx.id(), 7, "ns_300").unwrap();
        assert!(crate::economic::Journal::for_role(&path, &id, 7, "ns_300")
            .unwrap()
            .heaven_pending()
            .is_err());
        let db = Connection::open(&path).unwrap();
        assert_eq!(
            db.query_row::<String, _, _>("SELECT record_json FROM heaven_attempts_v1", [], |r| r
                .get(0))
                .unwrap(),
            raw
        );
        db.execute(
            "UPDATE heaven_attempts_v1 SET record_json=?",
            [serde_json::to_string(&original).unwrap()],
        )
        .unwrap();
    }
}
#[tokio::test]
async fn ruins_completed_rows_share_original_update_and_source_switch_lock() {
    let run = run_ruins(
        ruins_fixture(ruins_rows(only_ruins("sweep")), 7, None, NOW).await,
        HeavenWorld::new(7),
        HeavenFault::None,
        vec!["heavenruins".into()],
    )
    .await;
    assert_eq!(run.batch.unwrap().results[0].done, 1);
    let path = run.source.join("diamond_spending.sqlite3");
    let raw = fs::read(&path).unwrap();
    let guard = run.settings.guildboss_replacement_guard().unwrap();
    guard.recheck().unwrap();
    let db = Connection::open(&path).unwrap();
    db.busy_timeout(Duration::ZERO).unwrap();
    assert!(db.execute_batch("BEGIN IMMEDIATE").is_err());
    drop(db);
    drop(guard);
    assert_eq!(fs::read(&path).unwrap(), raw);
}
#[tokio::test]
async fn ruins_unknown_blocks_update_source_switch_but_different_role_remains_independent() {
    let prior = run_ruins(
        ruins_fixture(ruins_rows(only_ruins("sweep")), 7, None, NOW).await,
        HeavenWorld::new(7),
        HeavenFault::MissingAck,
        vec!["heavenruins".into()],
    )
    .await;
    assert_eq!(prior.batch.unwrap().results[0].kind, Kind::Pending);
    let path = prior.source.join("diamond_spending.sqlite3");
    let original = heaven_rows(&path);
    assert!(prior.settings.guildboss_replacement_guard().is_err());
    let target = prior.root.path().join("new-source");
    fs::create_dir(&target).unwrap();
    fs::write(target.join("task_params.json"), b"{}").unwrap();
    let saved = prior.settings.snapshot().unwrap();
    assert!(prior
        .settings
        .import_folder(saved.revision.as_deref(), &target)
        .is_err());
    let other = run_ruins(
        ruins_fixture(json!({}), 9, Some(prior.source.clone()), NOW).await,
        HeavenWorld::new(9),
        HeavenFault::None,
        vec!["heavenruins".into()],
    )
    .await;
    assert_eq!(other.batch.unwrap().results[0].done, 1);
    let records = heaven_rows(&path);
    assert_eq!(records.len(), 2);
    assert_eq!(records[0], original[0]);
}
#[tokio::test]
async fn ruins_commit_completion_keeps_exact_confirmed_prefix_without_second_writer() {
    crate::transport::heaven_native::set_test_hook(
        "before-journal-create",
        Box::new(|cancel| {
            crate::transport::heaven_native::set_commit_fixture(
                "complete",
                Box::new(move || cancel.cancel()),
            )
        }),
    );
    let run = run_ruins(
        ruins_fixture(ruins_rows(only_ruins("sweep")), 7, None, NOW).await,
        HeavenWorld::new(7),
        HeavenFault::None,
        vec!["heavenruins".into()],
    )
    .await;
    assert_eq!(run.batch.unwrap().results[0].done, 1);
    assert_eq!(run.trace.writes.len(), 1);
    let records = heaven_rows(&run.source.join("diamond_spending.sqlite3"));
    assert_eq!(records.len(), 1);
    assert_eq!(records[0]["state"], "complete");
    assert_eq!(records[0]["before"]["schema"], 2);
}
#[tokio::test]
async fn ruins_alias_normal_saved_batch_uses_the_same_native_heaven_actor() {
    let fixture = ruins_fixture(ruins_rows(only_ruins("sweep")), 7, None, NOW).await;
    let Fixture {
        root,
        source,
        accounts,
        settings: _,
        authority,
        actor,
        peer,
        native_started,
    } = fixture;
    let store = AccountStore::new(accounts);
    let saved = store.snapshot().unwrap();
    let selected = store
        .select_batch(saved.revision.as_deref(), &[saved.accounts[0].id.clone()])
        .unwrap();
    let (service, admission, http) = authority.recruit180_into_service();
    http.repeat_first_pending_for_fixture(1);
    let controller = crate::batch::Controller::connected_recruit180_fixture(service);
    let id = controller
        .start(crate::batch::Request {
            accounts: selected,
            mode: crate::batch::Mode::Tasks,
            concurrency: 1,
            keys: vec!["heavenruins".into()],
            admission,
        })
        .unwrap();
    let mut peer = peer.unwrap();
    let mut world = HeavenWorld::new(7);
    let wait = async {
        tokio::time::timeout(Duration::from_secs(95), async {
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
        Box::pin(wait),
        actor.unwrap().run(),
        Box::pin(heaven_peer(
            &mut peer,
            &mut world,
            HeavenFault::None,
            native_started
        ))
    );
    let batch = controller.snapshot().await;
    assert_eq!(batch.rows[0].status, crate::batch::Status::Completed);
    assert_eq!(batch.rows[0].results[0].task, "heavenruins");
    assert_eq!(batch.rows[0].results[0].done, 1);
    assert_eq!(trace.writes.len(), 1);
    assert_eq!(http.completed().0, 0);
    assert_eq!(
        heaven_rows(&source.join("diamond_spending.sqlite3"))[0]["before"]["schema"],
        2
    );
    drop(root);
}
#[tokio::test]
async fn ruins_original_handed_and_final_socket_cancellation_never_send_or_borrow_heaven_row() {
    for point in ["after-handed", "before-socket-enter"] {
        crate::transport::heaven_native::set_test_hook(point, Box::new(|cancel| cancel.cancel()));
        let run = run_ruins(
            ruins_fixture(ruins_rows(only_ruins("sweep")), 7, None, NOW).await,
            HeavenWorld::new(7),
            HeavenFault::None,
            vec!["heavenruins".into()],
        )
        .await;
        assert_eq!(run.batch.unwrap().results[0].done, 0);
        assert!(run.trace.writes.is_empty());
        let records = heaven_rows(&run.source.join("diamond_spending.sqlite3"));
        assert_eq!(records.len(), 1);
        assert_eq!(records[0]["state"], "not_sent");
        assert_eq!(records[0]["before"]["schema"], 2);
        assert!(records[0]["wire"].is_null());
    }
}
#[tokio::test]
async fn ruins_wire_sql_wait_rechecks_original_saved_source_even_for_alias_route() {
    for change in [false, true] {
        let fixture = ruins_fixture(ruins_rows(only_ruins("sweep")), 7, None, NOW).await;
        let source = fixture.source.clone();
        let path = source.join("diamond_spending.sqlite3");
        let (done, wait) = std::sync::mpsc::channel();
        crate::transport::heaven_native::set_test_hook(
            "wire-sql",
            Box::new(move |cancel| {
                let db = Connection::open(&path).unwrap();
                db.execute_batch("BEGIN EXCLUSIVE").unwrap();
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(120));
                    if change {
                        equal_replace(&source.join("task_params.json"));
                    } else {
                        cancel.cancel();
                    }
                    db.execute_batch("ROLLBACK").unwrap();
                    done.send(()).unwrap();
                });
            }),
        );
        let run = run_ruins(
            fixture,
            HeavenWorld::new(7),
            HeavenFault::None,
            vec!["heavenruins".into()],
        )
        .await;
        wait.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(run.batch.unwrap().results[0].done, 0);
        assert!(run.trace.writes.is_empty());
        assert_eq!(
            heaven_rows(&run.source.join("diamond_spending.sqlite3"))[0]["state"],
            "not_sent"
        );
    }
}
#[tokio::test]
async fn ruins_respects_both_old_task_unknown_aliases_without_rewriting_legacy_records() {
    for key in ["heaven", "heavenruins"] {
        // This is an original preexisting unknown, captured by the actual
        // prepared source admission; it is not an external edit after capture.
        let seed=tempfile::tempdir().unwrap();let source=seed.path().join("legacy");fs::create_dir(&source).unwrap();
        fs::write(source.join("task_params.json"),serde_json::to_vec(&ruins_rows(only_ruins("sweep"))).unwrap()).unwrap();
        fs::write(source.join("unattended.lock"),b"").unwrap();
        let identity =
            crate::spending::identity("recruit71", Channel::Gjx.id(), 7, "ns_300").unwrap();
        let raw=serde_json::to_vec(&json!({"schema":1,"enabled":false,"roles":{(identity):{"daily_state":"done","daily_blocked":{(key):"original unknown"}}}})).unwrap();
        fs::write(source.join("unattended.json"), &raw).unwrap();
        let fixture=ruins_fixture(json!({}),7,Some(source),NOW).await;
        let run = run_ruins(
            fixture,
            HeavenWorld::new(7),
            HeavenFault::None,
            vec!["heavenruins".into()],
        )
        .await;
        assert_eq!(run.batch.unwrap().results[0].kind, Kind::Failed);
        assert!(run.trace.writes.is_empty());
        assert!(!run.source.join("diamond_spending.sqlite3").exists());
        assert_eq!(fs::read(run.source.join("unattended.json")).unwrap(), raw);
    }
}
