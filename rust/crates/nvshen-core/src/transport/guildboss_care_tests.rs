//! Original protected DAILY reservation, actual Actor/TCP, no result DTO injection.
use super::*;
use crate::care::runtime_store::Store as RuntimeStore;

#[inline(never)]
fn daily_fixture_options(origin: Instant, options: Value) -> std::pin::Pin<Box<dyn std::future::Future<Output = Fixture>>> {
    Box::pin(daily_fixture_inner(origin, options))
}
async fn daily_fixture_inner(origin:Instant, options:Value)->Fixture {
    let first = fixture_guild(options).await;
    let Fixture {
        root,
        source,
        accounts,
        settings,
        authority,
        actor,
        peer,
        ..
    } = first;
    drop((authority, actor, peer));
    let saved = settings.snapshot().unwrap();
    let mut care = saved.care;
    care["daily"]["enabled"] = json!(true);
    care["daily"]["time"] = json!("00:00");
    care["daily"]["catch_up"] = json!(true);
    for kind in ["dispatch", "gem", "goldtouch", "exploration"] {
        care[kind]["enabled"] = json!(false);
    }
    care["dispatch"]["idle_enabled"] = json!(false);
    settings
        .save_care(saved.revision.as_deref(), None, care)
        .unwrap();
    let saved = settings.snapshot().unwrap();
    let execution = ExecutionAdmission::load(
        &settings,
        saved.revision.as_deref(),
        &root.path().join("free-rewards-v1.sqlite3"),
    )
    .unwrap();
    let store = AccountStore::new(accounts.clone());
    let all = store.snapshot().unwrap();
    let id = all.accounts[0].id.clone();
    let guard = store
        .select_batch(all.revision.as_deref(), std::slice::from_ref(&id))
        .unwrap()
        .guard_for(&id)
        .unwrap()
        .unwrap();
    // Common server model is provided at the actual initial native producer.
    // No previously created NativeClock/NativeTime is edited or rebound.
    let (session, mut actor, peer, scope, _) =
        crate::transport::close_diagnostic_tests::seeded_actor274(
            7,
            NOW + origin.elapsed().as_secs() as u32,
        )
        .await;
    actor.heartbeat_interval = Duration::from_secs(600);
    let clock = actor
        .native_clock
        .as_ref()
        .unwrap()
        .observation(session.scope_nonce())
        .unwrap();
    let authority = Authority::selected(
        &root.path().join("leases"),
        session,
        scope,
        clock,
        Constraints::role_day(),
        execution,
        guard,
        Purpose::Daily,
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
        native_started: origin,
    }
}
fn runtime(path: &Path) -> RuntimeStore {
    let identity = crate::spending::identity("recruit71", "gjx", 7, "ns_300").unwrap();
    let day = chrono::DateTime::from_timestamp(i64::from(NOW), 0)
        .unwrap()
        .with_timezone(&chrono::FixedOffset::east_opt(28800).unwrap())
        .format("%Y-%m-%d")
        .to_string();
    let mut state = json!({"schema":1,"enabled":true,"roles":{}});
    state["roles"][identity] = json!({"daily_day":day,"daily_state":"done","daily_next_at":NOW-1,
        "daily_retry":["guildboss","sign"],"daily_attempts":1,"daily_attempt_day":day,"daily_blocked":{},"daily_finalization_blocked":true});
    fs::write(
        path,
        crate::credentials::protect(
            &serde_json::to_vec(&json!({"schema":1,"state":state,"pending":null})).unwrap(),
        )
        .unwrap(),
    )
    .unwrap();
    RuntimeStore::new(path.into()).unwrap()
}
async fn owned_daily(fault: Fault) {
    let Fixture {
        root,
        source,
        accounts,
        settings,
        authority,
        actor,
        peer,
        native_started,
    } = daily_fixture_options(Instant::now(), json!({"want":0,"dry_run":true,"buy_limit":0})).await;
    let (service, admission, http) = authority.arena315_into_service().await;
    let account_store = AccountStore::new(accounts);
    let all = account_store.snapshot().unwrap();
    let runtime = runtime(&root.path().join("caretaker.protected"));
    let before = runtime.snapshot().unwrap();
    let plan = before
        .plan_native315(
            &all.accounts,
            &settings.snapshot().unwrap().care,
            i64::from(NOW),
        )
        .unwrap()
        .unwrap();
    let identity = crate::spending::identity("recruit71", "gjx", 7, "ns_300").unwrap();
    assert_eq!(
        plan.daily_native_keys315(&identity).unwrap(),
        vec!["guildboss"]
    );
    assert!(plan.native_guildboss().unwrap());
    let selection = account_store
        .select_batch(all.revision.as_deref(), &plan.account_ids())
        .unwrap();
    let reservation = runtime
        .reserve_selected(before.revision.as_deref(), &plan, &selection)
        .unwrap();
    let bound = runtime
        .bind_daily190(&reservation, &plan, &admission, &selection)
        .unwrap();
    let guard = selection.guard_for(&all.accounts[0].id).unwrap().unwrap();
    let role = crate::login::gateway::Role {
        rid: 7,
        server_id: "ns_300".into(),
        name: "Fixture".into(),
        level: 80,
    };
    let owner = bound.select(guard, "recruit71", "gjx", &role).unwrap();
    let (_, selected) = selection.into_iter().next().unwrap();
    service
        .recruit180_connected_selected_fixture(selected)
        .await
        .unwrap();
    let mut peer = peer.unwrap();
    let mut world = World::new();
    world.progress = 2;
    world.count = 1;
    let cancel = CancellationToken::new();
    let queued = async {
        let mut future = service.run_daily_guildboss(7, admission.clone(), owner.clone());
        let result = tokio::select! {biased;result=&mut future=>result,_=cancel.cancelled()=>{service.cancel();future.await}};
        service.disconnect().await;
        result.unwrap()
    };
    let (facts, (), trace) = tokio::join!(
        Box::pin(queued),
        actor.unwrap().run(),
        Box::pin(serve_guild(
            &mut peer,
            &mut world,
            fault,
            &cancel,
            native_started,
            &source
        ))
    );
    assert_eq!(trace.attempts.len(), 1);
    facts.require_daily_owner(&owner).unwrap();
    if fault == Fault::None {
        assert!(facts.completed() && facts.daily_complete());
        owner.report_guildboss(&facts).unwrap();
        assert!(owner.report_guildboss(&facts).is_err());
        owner.finish_unstarted315().unwrap();
        let settled = bound.settle(&reservation).unwrap();
        assert!(settled.pending_id.is_none());
        let row = &settled.ledger.value()["roles"][&identity];
        assert_eq!(row["daily_retry"], json!(["sign"]));
        assert!(row["daily_success_at"].is_null());
        assert_eq!(
            guild_records(&source.join("diamond_spending.sqlite3"))[0]["state"],
            "complete"
        );
    } else {
        assert!(facts.pending());
        assert!(owner.report_guildboss(&facts).is_err());
        assert!(owner.finish_unstarted315().is_err());
        assert!(bound.settle(&reservation).is_err());
        let kept = runtime.snapshot().unwrap();
        assert_eq!(kept.pending_id.as_deref(), Some(reservation.id()));
        assert_eq!(
            kept.ledger.value()["roles"][&identity]["daily_state"],
            "reserved"
        );
        assert_ne!(
            guild_records(&source.join("diamond_spending.sqlite3"))[0]["state"],
            "complete"
        );
    }
    assert!(ledger(&source.join("diamond_spending.sqlite3")).is_empty());
    assert_eq!(http.completed().0, 0);
}
#[tokio::test]
async fn guildboss_daily_original_started_reported_consumes_native90013_once_and_preserves_unrelated_retry(
) {
    owned_daily(Fault::None).await;
}
#[tokio::test]
async fn guildboss_daily_unknown_outcome_keeps_original_runtime_and_native_attempt() {
    owned_daily(Fault::DoubleCount).await;
}
#[tokio::test]
async fn guildboss_daily_cancel_after_ack_keeps_started_reservation_without_replay() {
    owned_daily(Fault::CancelAck).await;
}
#[tokio::test]
async fn guildboss_daily_settings_and_native_identity_changes_keep_original_unknown() {
    for fault in [Fault::SourceAfterAck, Fault::ForeignRole] {
        owned_daily(fault).await;
    }
}
#[inline(never)]
fn timer(fault: Fault) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()>>> {
    Box::pin(timer_inner(fault))
}

async fn timer_inner(fault: Fault) {
    let origin = Instant::now();
    // V8 preserves the original dry_run setting. This real-write timer case
    // therefore saves an explicit consuming policy; the direct legacy DAILY
    // cases above keep their original manual dry_run=true input unchanged.
    let probe = daily_fixture_options(origin,json!({"want":3,"dry_run":false,"buy_limit":0})).await;
    let worker = daily_fixture_options(origin,json!({"want":3,"dry_run":false,"buy_limit":0})).await;
    for fixture in [&probe,&worker]{
        let current=fixture.settings.snapshot().unwrap();
        let original=crate::guildboss::Options::complete_daily(&current.params["guildboss"]).unwrap();
        assert!(!original.non_consuming(),"actual timer fault must reach a consuming native producer");
    }
    let runtime = runtime(&probe.root.path().join("caretaker.protected"));
    let request = crate::batch::CaretakerRequest {
        accounts: AccountStore::new(probe.accounts.clone()),
        settings: probe.settings.clone(),
        runtime: runtime.clone(),
        reward_journal: probe.root.path().join("free-rewards-v1.sqlite3"),
    };
    let journal_source = probe.source.clone();
    let Fixture {
        root: _p_root,
        authority: p_authority,
        actor: p_actor,
        peer: p_peer,
        native_started: p_start,
        ..
    } = probe;
    let Fixture {
        root: _w_root,
        authority: w_authority,
        actor: w_actor,
        peer: w_peer,
        native_started: w_start,
        ..
    } = worker;
    let (p_service, _, p_http) = p_authority.arena315_into_service().await;
    let (w_service, _, w_http) = w_authority.arena315_into_service().await;
    w_http.repeat_first_pending_for_fixture(1);
    let controller =
        crate::batch::Controller::daily190_connected_timer_fixture(vec![p_service, w_service]);
    let id = controller.start_caretaker(request).unwrap();
    let mut pp = p_peer.unwrap();
    let mut wp = w_peer.unwrap();
    let mut p_world = World::new();
    let mut w_world = World::new();
    w_world.daily_sign_failure = true;
    w_world.progress = 2;
    w_world.count = 1;
    let cancel = CancellationToken::new();
    let monitor = async {
        tokio::time::timeout(Duration::from_secs(90), async {
            loop {
                let state = controller.caretaker_snapshot().unwrap();
                if state.completed_rounds >= 1 || state.error.is_some() {
                    break;
                }
                let batch = controller.snapshot().await;
                if fault != Fault::None
                    && !batch.active
                    && batch.rows.iter().any(|r| !r.results.is_empty())
                {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .unwrap();
        let stopped=controller.stop_caretaker(&id).await;
        if fault==Fault::None {stopped.unwrap();}
        else {assert_eq!(stopped.unwrap_err(),"周期托管原批次断开或结算未完成");}
    };
    let ((), (), (), p_trace, w_trace) = tokio::join!(
        Box::pin(monitor),
        p_actor.unwrap().run(),
        w_actor.unwrap().run(),
        Box::pin(serve_guild(
            &mut pp,
            &mut p_world,
            Fault::None,
            &cancel,
            p_start,
            &journal_source
        )),
        Box::pin(serve_guild(
            &mut wp,
            &mut w_world,
            fault,
            &cancel,
            w_start,
            &journal_source
        ))
    );
    assert!(p_trace.attempts.is_empty());
    assert!(p_trace.commands.iter().all(|c| *c == 1199));
    assert_eq!(w_trace.attempts.len(), 1);
    assert!(w_trace.commands.iter().filter(|c| **c == 1199).count() >= 2);
    let identity = crate::spending::identity("recruit71", "gjx", 7, "ns_300").unwrap();
    let final_state = runtime.snapshot().unwrap();
    if fault == Fault::None {
        assert!(final_state.pending_id.is_none());
        assert_eq!(
            final_state.ledger.value()["roles"][&identity]["daily_retry"],
            json!(["sign"])
        );
    } else {
        assert!(final_state.pending_id.is_some());
        assert_eq!(
            final_state.ledger.value()["roles"][&identity]["daily_state"],
            "reserved"
        );
    }
    assert_eq!(
        guild_records(&journal_source.join("diamond_spending.sqlite3")).len(),
        1
    );
    for (h,expected) in [(p_http,2),(w_http,3)] {
        let(remaining,requests)=h.completed();assert_eq!(remaining,0);assert_eq!(requests.len(),expected);
    }
}
#[tokio::test]
async fn guildboss_timer_actual_probe_original_reservation_one_write_and_closed_sessions() {
    timer(Fault::None).await;
}
#[tokio::test]
async fn guildboss_timer_actual_unknown_keeps_native_and_runtime_pending_after_shutdown() {
    timer(Fault::DoubleCount).await;
}
#[tokio::test]
async fn guildboss_public_service_uses_original_settings_and_actor_without_dto_sender() {
    let Fixture {
        root: _root,
        source,
        authority,
        actor,
        peer,
        native_started,
        ..
    } = fixture_guild(json!({"want":1,"buy_limit":0})).await;
    let mut peer = peer.unwrap();
    let mut world = World::new();
    let cancel = CancellationToken::new();
    let queued = authority.recruit180_public_keys(false, vec!["guildboss".into()]);
    let (result, (), trace) = tokio::join!(
        queued,
        actor.unwrap().run(),
        serve_guild(
            &mut peer,
            &mut world,
            Fault::None,
            &cancel,
            native_started,
            &source
        )
    );
    let batch = result.unwrap();
    assert_eq!(batch.results.len(), 1);
    assert_eq!(batch.results[0].task, "guildboss");
    assert_eq!(batch.results[0].done, 1);
    assert!(batch.remaining.is_empty());
    assert_eq!(trace.attempts.len(), 1);
}
#[tokio::test]
async fn guildboss_public_batch_uses_original_selection_controller_and_one_native_attempt() {
    let Fixture {
        root: _root,
        source,
        accounts,
        authority,
        actor,
        peer,
        native_started,
        ..
    } = fixture_guild(json!({"want":1,"buy_limit":0})).await;
    let store = AccountStore::new(accounts);
    let all = store.snapshot().unwrap();
    let selected = store
        .select_batch(all.revision.as_deref(), &[all.accounts[0].id.clone()])
        .unwrap();
    let (service, admission, http) = authority.recruit180_into_service();http.repeat_first_pending_for_fixture(1);
    let controller = crate::batch::Controller::connected_recruit180_fixture(service);
    let id = controller
        .start(crate::batch::Request {
            accounts: selected,
            mode: crate::batch::Mode::Tasks,
            concurrency: 1,
            keys: vec!["guildboss".into()],
            admission,
        })
        .unwrap();
    let mut peer = peer.unwrap();
    let mut world = World::new();
    let cancel = CancellationToken::new();
    let monitor = async {
        tokio::time::timeout(Duration::from_secs(90), async {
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
        monitor,
        actor.unwrap().run(),
        serve_guild(
            &mut peer,
            &mut world,
            Fault::None,
            &cancel,
            native_started,
            &source
        )
    );
    let state = controller.snapshot().await;
    assert_eq!(state.rows[0].status, crate::batch::Status::Completed);
    assert_eq!(state.rows[0].results[0].done, 1);
    assert!(state.rows[0].remaining.is_empty());
    assert_eq!(trace.attempts.len(), 1);
    assert_eq!(http.completed().0, 0);
    let rows=guild_records(&source.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),1);
    assert_eq!(rows[0]["state"],"complete");assert_eq!(rows[0]["before"]["options"],json!({"want":1,"buy_limit":0}));
    assert_eq!(rows[0]["known"]["facts"]["dailyBefore"]["value"],0);assert_eq!(rows[0]["known"]["facts"]["dailyAfter"]["value"],1);
    assert_eq!(rows[0]["known"]["facts"]["goldSpent"],0);assert_eq!(rows[0]["known"]["facts"]["grantsReplay"],false);
    assert!(!trace.commands.contains(&21312));assert!(ledger(&source.join("diamond_spending.sqlite3")).is_empty());
}


fn public_guild45_catalog() {
    assert!(crate::tasks::ENABLED.contains(&"guildboss"));
    assert!(!crate::tasks::recruit_entry180_fixture::admitted(&["guildboss".into()]));
    assert!(crate::plan(&["guildboss".into()]).unwrap().runnable);
    for key in ["guildrace"] {assert!(crate::tasks::ENABLED.contains(&key));}
}
#[inline(never)]
fn public_fixture45(options:Value)->std::pin::Pin<Box<dyn std::future::Future<Output=Fixture>>> {
    Box::pin(fixture_guild(options))
}
struct PublicGuildRun45 {
    batch:Result<crate::tasks::Batch,String>,trace:GuildTrace,http_remaining:usize,
    fixture:(tempfile::TempDir,PathBuf,PathBuf,Store),
}
#[inline(never)]
fn normal_guild45(fixture:Fixture,world:World,fault:Fault)->std::pin::Pin<Box<dyn std::future::Future<Output=PublicGuildRun45>>> {
    Box::pin(normal_guild45_inner(fixture,world,fault))
}
async fn normal_guild45_inner(fixture:Fixture,mut world:World,fault:Fault)->PublicGuildRun45 {
    public_guild45_catalog();
    let Fixture {root,source,accounts,settings,authority,actor,peer,native_started}=fixture;
    let (service,execution,http)=authority.arena315_into_service().await;let mut peer=peer.unwrap();let cancel=CancellationToken::new();
    let queued=async {
        assert!(service.run_tasks(vec!["guildboss".into()],7,7,"ns_300".into(),execution.reward_admission().clone()).await.is_err());
        let mut future=Box::pin(service.run_admitted_tasks(vec!["guildboss".into()],7,7,"ns_300".into(),execution));
        let result=tokio::select! {biased;value=&mut future=>value,_=cancel.cancelled()=>{service.cancel();future.await}};
        service.disconnect().await;result
    };
    let (batch,(),trace)=tokio::join!(queued,actor.unwrap().run(),serve_guild(&mut peer,&mut world,fault,&cancel,native_started,&source));
    PublicGuildRun45 {batch,trace,http_remaining:http.completed().0,fixture:(root,source,accounts,settings)}
}
#[tokio::test]
async fn guildboss_public45_normal_service_zero_preview_and_legacy_v1_unknown_do_not_create_native_attempts() {
    for mode in [0u8,1,2] {
        let options=if mode==0 {json!({"want":0,"dry_run":false,"buy_limit":0})}
            else{json!({"want":3,"dry_run":mode==1,"buy_limit":1})};
        let fixture=public_fixture45(options).await;let path=fixture.source.join("diamond_spending.sqlite3");assert!(!path.exists());
        let receipt=fixture.source.join("guildboss_paid_receipts").join(format!("{}.json",crate::legacy_giftcode::role_digest(7,"ns_300").unwrap()));
        let old=if mode==2 {
            fs::create_dir_all(receipt.parent().unwrap()).unwrap();let bytes=serde_json::to_vec(&json!({"schema":1,"role":[7,"ns_300"],"pending":{"day":1,"boss":9301,"max_gold":20,"before":{},"gold":10000}})).unwrap();fs::write(&receipt,&bytes).unwrap();Some(bytes)
        }else{None};
        let run=normal_guild45(fixture,World::new(),Fault::None).await;let batch=run.batch.unwrap();
        assert_eq!(run.http_remaining,0);
        assert_eq!(batch.results[0].done,0);assert!(run.trace.attempts.is_empty());assert!(guild_records(&path).is_empty());
        if mode!=2 {assert!(!path.exists());}
        assert_eq!(batch.results[0].kind,if mode==0 {crate::free_rewards::Kind::Skipped}else if mode==1 {crate::free_rewards::Kind::Queried}else{crate::free_rewards::Kind::Pending});
        if mode==0 {assert!(run.trace.commands.is_empty());}
        if let Some(bytes)=old {assert_eq!(fs::read(&receipt).unwrap(),bytes);}
    }
}
#[tokio::test]
async fn guildboss_public45_normal_service_unknown_cancel_and_source_replacement_keep_same_attempt_across_normal_restart() {
    for fault in [Fault::DoubleCount,Fault::CancelAck,Fault::SourceAfterAck] {
        let mut world=World::new();world.progress=2;world.count=1;
        let run=normal_guild45(public_fixture45(json!({"want":1,"buy_limit":0})).await,world,fault).await;
        assert_eq!(run.http_remaining,0);
        let result=&run.batch.unwrap().results[0];assert_eq!(result.kind,crate::free_rewards::Kind::Pending);assert_eq!(result.done,0);
        assert_eq!(run.trace.attempts.len(),1);let path=run.fixture.1.join("diamond_spending.sqlite3");
        let rows=guild_records(&path);assert_eq!(rows.len(),1);assert_ne!(rows[0]["state"],"complete");let attempt=rows[0]["before"]["attempt"].clone();
        let journal=fs::read(&path).unwrap();
        let (root,source,accounts,settings)=run.fixture;
        let (root,source,accounts,settings)=if fault==Fault::SourceAfterAck {
            let replaced=normal_guild45(Fixture::bind(root,source,accounts,settings,Purpose::Manual).await,World::new(),Fault::None).await;
            assert_eq!(replaced.batch.unwrap_err(),"Original guildboss source/settings changed");
            assert_eq!(replaced.http_remaining,2);
            assert!(replaced.trace.commands.is_empty());
            assert_eq!(fs::read(&path).unwrap(),journal);
            let (root,source,accounts,settings)=replaced.fixture;
            let input=source.join("task_params.json");
            let retained=input.with_extension("recruit111-original");
            assert_eq!(fs::read(&input).unwrap(),fs::read(&retained).unwrap());
            fs::rename(&input,input.with_extension("replaced")).unwrap();
            fs::rename(retained,input).unwrap();
            (root,source,accounts,settings)
        }else{(root,source,accounts,settings)};
        let retry=normal_guild45(Fixture::bind(root,source,accounts,settings,Purpose::Manual).await,World::new(),Fault::None).await;
        assert_eq!(retry.http_remaining,0);
        assert_eq!(retry.batch.unwrap().results[0].kind,crate::free_rewards::Kind::Pending);assert!(retry.trace.attempts.is_empty());
        assert_eq!(fs::read(&path).unwrap(),journal);
        assert_eq!(guild_records(&path),rows);assert_eq!(guild_records(&path)[0]["before"]["attempt"],attempt);
    }
}
#[tokio::test]
async fn guildboss_public45_normal_service_retains_one_confirmed_free_prefix_before_second_unknown_and_never_replays_either() {
    let run=normal_guild45(public_fixture45(json!({"want":3,"buy_limit":0})).await,World::new(),Fault::SecondDoubleCount).await;
    assert_eq!(run.http_remaining,0);
    let batch=run.batch.unwrap();assert_eq!(batch.results[0].kind,crate::free_rewards::Kind::Pending);assert_eq!(batch.results[0].done,1);
    assert_eq!(batch.results[0].evidence[0]["swept"],1);assert_eq!(batch.results[0].evidence[0]["pending"],true);
    assert_eq!(run.trace.attempts.len(),2);let path=run.fixture.1.join("diamond_spending.sqlite3");let rows=guild_records(&path);
    assert_eq!(rows.len(),2);assert_eq!(rows[0]["state"],"complete");assert_ne!(rows[1]["state"],"complete");
    let (root,source,accounts,settings)=run.fixture;
    let retry=normal_guild45(Fixture::bind(root,source,accounts,settings,Purpose::Manual).await,World::new(),Fault::None).await;
    assert_eq!(retry.http_remaining,0);
    assert_eq!(retry.batch.unwrap().results[0].kind,crate::free_rewards::Kind::Pending);assert!(retry.trace.attempts.is_empty());assert_eq!(guild_records(&path),rows);
}
