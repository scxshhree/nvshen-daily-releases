//! Actual public service/controller/DAILY calls use the retained native TCP peer.
use super::*;
use crate::free_rewards::Kind;

struct Public315 {
    batch:Result<crate::tasks::Batch,String>,trace:ArenaTrace235,
    root:tempfile::TempDir,source:PathBuf,accounts:PathBuf,settings:Store,
}
#[inline(never)]
fn public315(fixture:Fixture,world:ArenaWorld235,fault:ArenaFault235)
    ->std::pin::Pin<Box<dyn std::future::Future<Output=Public315>>> {
    Box::pin(public_inner315(fixture,world,fault,&["arena"]))
}
async fn public_inner315(fixture:Fixture,mut world:ArenaWorld235,fault:ArenaFault235,keys:&[&str])->Public315 {
    let Fixture {root,source,accounts,settings,authority,actor,peer,native_started}=fixture;
    let (service,execution,http)=authority.arena315_into_service().await;
    let rid=world.rid;let server=world.server.clone();
    let mut peer=peer.unwrap();let cancel=CancellationToken::new();
    let queued=async {
        assert!(service.run_tasks(vec!["arena".into()],7,rid,server.clone(),execution.reward_admission().clone()).await.is_err());
        let future=service.run_admitted_tasks(keys.iter().map(|key|(*key).to_owned()).collect(),7,rid,server,execution);tokio::pin!(future);
        let result=tokio::select! {biased;result=&mut future=>result,
            _=cancel.cancelled()=>{service.cancel();future.await}};
        service.disconnect().await;result
    };
    let (batch,(),trace)=tokio::join!(queued,actor.unwrap().run(),serve235(&mut peer,&mut world,fault,&cancel,native_started,&source));
    let (remaining,requests)=http.completed();assert_eq!(remaining,0);assert_eq!(requests.len(),2);
    Public315 {batch,trace,root,source,accounts,settings}
}

async fn run_local_arena(root: tempfile::TempDir, account: &str, world: ArenaWorld235, fault: ArenaFault235) -> Public315 {
    let source = root.path().join("legacy");
    let accounts = root.path().join("accounts-v1.json");
    let settings = Store::new(root.path().join("settings-v1.protected"));
    let (authority, actor, peer, native_started) = bind_arena_workspace(root.path(), account, world.now).await;
    public315(Fixture { root, source, accounts, settings, authority, actor: Some(actor), peer: Some(peer), native_started }, world, fault).await
}

#[tokio::test]
async fn arena_local_workspace_keeps_free_and_ticket_paths_separate_without_buying() {
    let root = create_arena_workspace("arena", options235(2));
    let settings = root.path().join("settings-v1.protected");
    let saved = fs::read(&settings).unwrap();
    let mut world = ArenaWorld235::new(0);
    world.free = 1;
    world.tickets = 2;
    let run = run_local_arena(root, LOCAL_ARENA_ACCOUNTS[0], world, ArenaFault235::None).await;
    let batch = run.batch.unwrap();
    let result = &batch.results[0];
    assert_eq!(result.kind, Kind::Completed, "{}", result.detail);
    assert_eq!(result.done, 2);
    assert_eq!(result.evidence[0]["ticketsUsed"], 1);
    assert!(!run.trace.commands.contains(&20207));
    let rows = states235(&run.source.join("diamond_spending.sqlite3"));
    let facts = rows.iter().map(|(_, row)| serde_json::from_str::<Value>(row).unwrap()).collect::<Vec<_>>();
    assert_eq!(facts.len(), 2);
    assert!(facts.iter().all(|row| row["state"] == "complete"));
    assert_eq!(facts[0]["known"]["facts"]["freeAttemptsUsed"], 1);
    assert_eq!(facts[1]["known"]["facts"]["freeAttemptsUsed"], 0);
    assert!(!run.source.join("task_params.json").exists());
    assert_eq!(fs::read(settings).unwrap(), saved);
}

#[tokio::test]
async fn arena315_public_only_confirmed_idle_allows_next_task_without_completing_daily_goal() {
    for (free, complete_bag, empty_opponents, expected) in [
        (0, true, false, Kind::Ready),
        (1, false, true, Kind::Ready),
        (0, false, false, Kind::Deferred),
    ] {
        let root = create_arena_workspace("arena", options235(2));
        let settings = Store::new(root.path().join("settings-v1.protected"));
        let revision = settings.snapshot().unwrap().revision;
        settings.save_task(revision.as_deref(), "sign", json!({"dry_run":true})).unwrap();
        let (authority, actor, peer, native_started) = bind_arena_workspace(root.path(), LOCAL_ARENA_ACCOUNTS[0], NOW).await;
        let source = root.path().join("legacy");
        let accounts = root.path().join("accounts-v1.json");
        let fixture = Fixture {root,source,accounts,settings,authority,actor:Some(actor),peer:Some(peer),native_started};
        let mut world = ArenaWorld235::new(0);
        world.free = free;
        world.full_absence = complete_bag;
        world.opponents_empty = empty_opponents;
        world.sign_preview = true;
        let run = Box::pin(public_inner315(fixture, world, ArenaFault235::None, &["arena", "sign"])).await;
        let batch = run.batch.unwrap();
        let arena = &batch.results[0];
        assert_eq!(arena.kind, expected, "{}", arena.detail);
        assert_eq!(arena.done, 0);
        assert_eq!(arena.evidence[0]["dailyComplete"], false);
        assert_eq!(arena.evidence[0]["goalReached"], false);
        assert!(!run.trace.commands.iter().any(|command| [20203, 20206, 20207, 14101].contains(command)));
        assert!(states235(&run.source.join("diamond_spending.sqlite3")).is_empty());
        if expected == Kind::Ready {
            assert_eq!(arena.remaining_rewards, 0);
            assert_eq!((batch.results[1].task, &batch.results[1].kind), ("sign", &Kind::Queried));
            assert!(run.trace.commands.contains(&14100));
            assert!(batch.remaining.is_empty());
        } else {
            assert_eq!(batch.remaining, ["arena", "sign"]);
            assert_eq!(batch.results.len(), 1);
            assert!(!run.trace.commands.contains(&14100));
        }
        assert!(batch.history_error.is_none());
    }
}

#[tokio::test]
async fn arena_local_workspace_purchased_attempt_uses_existing_explicit_budget() {
    let mut options = options235(1);
    options["max_buy"] = json!(1);
    let root = create_arena_workspace("arena", options.clone());
    let settings = Store::new(root.path().join("settings-v1.protected"));
    let original = settings.snapshot().unwrap();
    let mut world = ArenaWorld235::new(1);
    world.free = 0;
    world.full_absence = true;
    let blocked = run_local_arena(root, LOCAL_ARENA_ACCOUNTS[0], world, ArenaFault235::None).await;
    assert_eq!(blocked.batch.unwrap().results[0].done, 0);
    assert!(!blocked.trace.commands.contains(&20207));
    let mut care = original.care;
    care["spending"]["reserve"] = json!(0);
    care["spending"]["day_limit"] = json!(20);
    care["spending"]["categories"]["other"] = json!(20);
    let saved = settings.save_care(original.revision.as_deref(), None, care).unwrap();
    let mut world = ArenaWorld235::new(1);
    world.free = 0;
    world.full_absence = true;
    let run = run_local_arena(blocked.root, LOCAL_ARENA_ACCOUNTS[0], world, ArenaFault235::None).await;
    let batch = run.batch.unwrap();
    assert_eq!(batch.results[0].kind, Kind::Completed, "{}", batch.results[0].detail);
    assert_eq!(batch.results[0].evidence[0]["bought"], 1);
    assert_eq!(settings.snapshot().unwrap().revision, saved.revision);
    assert_eq!(settings.snapshot().unwrap().params["arena"]["max_buy"], options["max_buy"]);
    let db = Connection::open_with_flags(run.source.join("diamond_spending.sqlite3"), OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let debit = db.query_row("SELECT reserved,spent,state FROM entries", [], |row|
        Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?, row.get::<_, String>(2)?))).unwrap();
    assert_eq!(debit, (20, 20, "confirmed".into()));
}

#[tokio::test]
async fn arena_local_workspace_keeps_unknown_battle_after_reopen_with_alias_next_day() {
    let root = create_arena_workspace("arena", options235(1));
    let result = run_local_arena(root, LOCAL_ARENA_ACCOUNTS[0], ArenaWorld235::new(1), ArenaFault235::CancelAck).await;
    let path = result.source.join("diamond_spending.sqlite3");
    let rows = states235(&path);
    assert_eq!(result.batch.unwrap().results[0].kind, Kind::Pending);
    assert_eq!(result.trace.draws.len(), 1);
    assert_eq!(rows.len(), 1);
    let mut world = ArenaWorld235::new(1);
    world.now = NOW + 86400;
    let replay = run_local_arena(result.root, LOCAL_ARENA_ACCOUNTS[1], world, ArenaFault235::None).await;
    assert_eq!(replay.batch.unwrap().results[0].kind, Kind::Pending);
    assert!(replay.trace.draws.is_empty());
    assert_eq!(states235(&path), rows);
}

#[tokio::test]
async fn arena315_public_manual_reaches_original_actor_first_real_then_skip_and_durable_history() {
    let run=public315(fixture235(options235(2)).await,ArenaWorld235::new(0),ArenaFault235::None).await;
    let batch=run.batch.unwrap();assert!(batch.remaining.is_empty());assert!(batch.stop_reason.is_none());
    assert_eq!(batch.results.len(),1);assert_eq!(batch.results[0].task,"arena");
    assert_eq!(batch.results[0].kind,Kind::Completed);assert_eq!(batch.results[0].done,2);
    assert_eq!(run.trace.draws.iter().map(|row|row["is_auto"].clone()).collect::<Vec<_>>(),vec![json!(0),json!(1)]);
    assert_eq!(states235(&run.source.join("diamond_spending.sqlite3")).len(),2);
    assert!(batch.history_id.is_some());assert!(batch.history_error.is_none());
    assert!(!run.trace.commands.iter().any(|command|[20206,20207,20209].contains(command)));
    assert!(crate::tasks::RewardOptions::from_saved("arena",&options235(2)).is_err());
}

#[tokio::test]
async fn arena315_public_saved_skip_false_keeps_a_genuine_battle_after_the_first_match() {
    let mut options=options235(1);options["is_auto"]=json!(false);
    let run=public315(fixture235(options).await,ArenaWorld235::new(1),ArenaFault235::SavedReal315).await;
    let batch=run.batch.unwrap();assert_eq!(batch.results[0].kind,Kind::Completed);assert_eq!(batch.results[0].done,1);
    assert_eq!(run.trace.draws.len(),1);assert_eq!(run.trace.draws[0]["is_auto"],0);
    assert!(run.trace.commands.contains(&20001));assert_eq!(states235(&run.source.join("diamond_spending.sqlite3")).len(),1);
}

#[tokio::test]
async fn arena315_public_preview_reads_original_conditions_without_reservation_fight_purchase_or_claim() {
    let mut options=options235(3);options["dry_run"]=json!(true);
    let run=public315(fixture235(options).await,ArenaWorld235::new(0),ArenaFault235::None).await;
    let batch=run.batch.unwrap();assert_eq!(batch.results[0].kind,Kind::Queried);assert_eq!(batch.results[0].done,0);
    assert!(batch.remaining.is_empty());assert!(run.trace.draws.is_empty());
    for command in [10300,20030,20200,20208,20201,20222,10400,10500] {assert!(run.trace.commands.contains(&command));}
    assert!(!run.trace.commands.iter().any(|command|[20203,20206,20207,20209].contains(command)));
    assert!(states235(&run.source.join("diamond_spending.sqlite3")).is_empty());
    let db=Connection::open(run.source.join("diamond_spending.sqlite3")).unwrap();
    // This fixture starts without a spending schema. A read-only preview must
    // preserve that absence instead of creating an empty ledger to satisfy a query.
    assert_eq!(db.query_row::<u32,_,_>("SELECT COUNT(*) FROM sqlite_master WHERE name='entries'",[],|row|row.get(0)).unwrap(),0);
}

#[tokio::test]
async fn arena315_public_conflicting_native90005_keeps_confirmed_combat_but_never_completes_the_daily_step() {
    for fault in [ArenaFault235::DuplicateDaily315,ArenaFault235::InvalidDailyFinish315] {
        let mut world=ArenaWorld235::new(1);world.finished=2;
        let run=public315(fixture235(options235(1)).await,world,fault).await;
        let batch=run.batch.unwrap();let result=&batch.results[0];
        assert_eq!(result.kind,Kind::Failed);assert_eq!(result.done,1);assert_eq!(batch.remaining,vec!["arena"]);
        assert_eq!(result.evidence[0]["dailyComplete"],false);assert_eq!(run.trace.draws.len(),1);
        let rows=states235(&run.source.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),1);
        let settled:Value=serde_json::from_str(&rows[0].1).unwrap();assert_eq!(settled["state"],"complete");
    }
}

#[tokio::test]
async fn arena315_public_cancel_after_ack_retains_pending_and_restart_cannot_send_a_second_battle() {
    let run=public315(fixture235(options235(1)).await,ArenaWorld235::new(1),ArenaFault235::CancelAck).await;
    let batch=run.batch.unwrap();assert_eq!(batch.results[0].kind,Kind::Pending);
    assert_eq!(batch.results[0].done,0);assert_eq!(batch.remaining,vec!["arena"]);
    let path=run.source.join("diamond_spending.sqlite3");let original=states235(&path);assert_eq!(original.len(),1);
    assert_eq!(run.trace.draws.len(),1);
    let saved=run.settings.snapshot().unwrap();run.settings.inject_external_change_for_test(saved.revision.as_deref(),|document|document["params"]["arena"]["dry_run"]=json!(true)).unwrap();
    let retry=public315(Fixture::bind(run.root,run.source,run.accounts,run.settings,Purpose::Manual).await,
        ArenaWorld235::new(1),ArenaFault235::None).await;
    let batch=retry.batch.unwrap();assert_eq!(batch.results[0].kind,Kind::Pending);
    assert_eq!(batch.remaining,vec!["arena"]);assert_eq!(batch.results[0].remaining_rewards,1);
    assert!(retry.trace.draws.is_empty());assert_eq!(states235(&path),original);
    let saved=retry.settings.snapshot().unwrap();retry.settings.inject_external_change_for_test(saved.revision.as_deref(),|document|document["params"]["arena"]["dry_run"]=json!(false)).unwrap();
    let retry=public315(Fixture::bind(retry.root,retry.source,retry.accounts,retry.settings,Purpose::Manual).await,
        ArenaWorld235::new(1),ArenaFault235::None).await;
    let batch=retry.batch.unwrap();assert_eq!(batch.results[0].kind,Kind::Pending);
    assert_eq!(batch.remaining,vec!["arena"]);assert!(retry.trace.draws.is_empty());assert_eq!(states235(&path),original);
}

#[tokio::test]
async fn arena315_public_two_independent_accounts_keep_one_pending_while_other_settles_its_native_free_battle() {
    let first=fixture235(options235(1)).await;let second=role315(9).await;
    let mut second_world=ArenaWorld235::new(1);second_world.rid=9;
    let (blocked,settled)=tokio::join!(public315(first,ArenaWorld235::new(1),ArenaFault235::CancelAck),
        public315(second,second_world,ArenaFault235::None));
    assert_eq!(blocked.batch.unwrap().results[0].kind,Kind::Pending);
    assert_eq!(settled.batch.unwrap().results[0].kind,Kind::Completed);
    assert_eq!(blocked.trace.draws.len(),1);assert_eq!(settled.trace.draws.len(),1);
    let a:Value=serde_json::from_str(&states235(&blocked.source.join("diamond_spending.sqlite3"))[0].1).unwrap();
    let b:Value=serde_json::from_str(&states235(&settled.source.join("diamond_spending.sqlite3"))[0].1).unwrap();
    assert_ne!(a["state"],"complete");assert_eq!(b["state"],"complete");
}

async fn role315(rid:u32)->Fixture {
    let root=tempfile::tempdir().unwrap();let source=root.path().join("legacy");fs::create_dir(&source).unwrap();
    fs::write(source.join("task_params.json"),serde_json::to_vec(&json!({"arena":options235(1)})).unwrap()).unwrap();
    let settings=Store::new(root.path().join("settings.protected"));settings.import_folder(None,&source).unwrap();
    let directory=root.path().join("accounts");fs::create_dir(&directory).unwrap();let accounts=directory.join("accounts.protected");
    let account_store=AccountStore::new(accounts.clone());let mut row=NewAccount::temporary("recruit71".into(),"synthetic-password".into(),Channel::Gjx);
    row.binding=Some(Binding {rid,server_id:"ns_300".into(),name:"Fixture".into()});let saved=account_store.add(None,row).unwrap();
    let id=saved.accounts[0].id.clone();let selection=account_store.select_batch(saved.revision.as_deref(),&[id.clone()]).unwrap();
    let guard=selection.guard_for(&id).unwrap().unwrap();let saved=settings.snapshot().unwrap();
    let execution=ExecutionAdmission::load(&settings,saved.revision.as_deref(),&root.path().join("free-rewards-v1.sqlite3")).unwrap();
    let (session,mut actor,peer,scope,_)=crate::transport::close_diagnostic_tests::seeded_actor274(rid,NOW).await;
    actor.heartbeat_interval=Duration::from_secs(600);let native_started=actor.native_clock.as_ref().unwrap().sampled_at_for_test();
    let clock=actor.native_clock.as_ref().unwrap().observation(session.scope_nonce()).unwrap();
    let role=crate::login::gateway::Role {rid,server_id:"ns_300".into(),name:"Fixture".into(),level:80};
    let authority=Authority::selected_role274(&root.path().join("leases"),session,scope,clock,Constraints::role_day(),execution,guard,Purpose::Manual,role).await;
    Fixture {root,source,accounts,settings,authority,actor:Some(actor),peer:Some(peer),native_started}
}

#[tokio::test]
async fn arena315_public_batch_controller_runs_same_native_service_and_keeps_terminal_report() {
    let Fixture {root:_root,source,accounts,settings:_,authority,actor,peer,native_started}=fixture235(options235(1)).await;
    let accounts=AccountStore::new(accounts);let all=accounts.snapshot().unwrap();
    let selection=accounts.select_batch(all.revision.as_deref(),&[all.accounts[0].id.clone()]).unwrap();
    let (service,admission,http)=authority.arena315_into_service().await;
    // Prepared admission and the native task each read the real policy.
    http.repeat_first_pending_for_fixture(1);
    let controller=crate::batch::Controller::connected_recruit180_fixture(service);
    let id=controller.start(crate::batch::Request {accounts:selection,mode:crate::batch::Mode::Tasks,concurrency:1,
        keys:vec!["arena".into()],admission}).unwrap();
    let mut peer=peer.unwrap();let mut world=ArenaWorld235::new(0);let cancel=CancellationToken::new();
    let monitor=async {
        tokio::time::timeout(Duration::from_secs(90),async {
            loop {let state=controller.snapshot().await;if !state.active {break;}
                tokio::time::sleep(Duration::from_millis(20)).await;}
        }).await.unwrap();
        controller.disconnect_all(&id).await.unwrap();
    };
    let ((),(),trace)=tokio::join!(monitor,actor.unwrap().run(),serve235(&mut peer,&mut world,ArenaFault235::None,&cancel,native_started,&source));
    let state=controller.snapshot().await;assert_eq!(state.rows.len(),1);assert!(state.rows[0].remaining.is_empty(),"{}",state.rows[0].detail);
    assert_eq!(state.rows[0].results.len(),1);assert_eq!(state.rows[0].results[0].done,1);
    assert_eq!(state.rows[0].status,crate::batch::Status::Completed,"{}",state.rows[0].detail);assert_eq!(trace.draws.len(),1);
    let (remaining,requests)=http.completed();assert_eq!(remaining,0);assert_eq!(requests.len(),3);
}

#[tokio::test]
async fn arena315_actual_two_account_batch_keeps_native_pending_independent_in_the_same_original_journal() {
    batch_two315().await;
}
#[inline(never)]
fn batch_two315()->std::pin::Pin<Box<dyn std::future::Future<Output=()>>> {Box::pin(batch_two_inner315())}
async fn batch_two_inner315() {
    let first=fixture235(options235(1)).await;let second=role315(9).await;
    let account_store=AccountStore::new(first.accounts.clone());let initial=account_store.snapshot().unwrap();
    let mut other=NewAccount::temporary("arena315-other".into(),"synthetic-other-secret".into(),Channel::Gjx);
    other.binding=Some(Binding {rid:9,server_id:"ns_300".into(),name:"Fixture".into()});
    let saved=account_store.add(initial.revision.as_deref(),other).unwrap();
    let ids=["recruit71","arena315-other"].iter().map(|account|saved.accounts.iter().find(|row|row.account==*account).unwrap().id.clone()).collect::<Vec<_>>();
    let selection=account_store.select_batch(saved.revision.as_deref(),&ids).unwrap();
    let Fixture {root:_first_root,source:first_source,authority:first_authority,actor:first_actor,peer:first_peer,native_started:first_started,..}=first;
    let Fixture {root:_second_root,source:second_source,authority:second_authority,actor:second_actor,peer:second_peer,native_started:second_started,..}=second;
    let journal=first_source.join("diamond_spending.sqlite3");
    let (first_service,admission,first_http)=first_authority.arena315_into_service().await;
    let (second_service,_,second_http)=second_authority.arena315_into_service().await;
    for http in [&first_http,&second_http] {http.repeat_first_pending_for_fixture(1);}
    second_service.arena315_fixture_account("arena315-other","synthetic-other-secret").await.unwrap();
    let controller=crate::batch::Controller::daily190_connected_timer_fixture(vec![first_service,second_service]);
    let id=controller.start(crate::batch::Request {accounts:selection,mode:crate::batch::Mode::Tasks,
        concurrency:2,keys:vec!["arena".into()],admission}).unwrap();
    let mut first_peer=first_peer.unwrap();let mut second_peer=second_peer.unwrap();
    let mut first_world=ArenaWorld235::new(1);let mut second_world=ArenaWorld235::new(1);second_world.rid=9;
    let cancel=CancellationToken::new();
    let monitor=async {
        tokio::time::timeout(Duration::from_secs(90),async {
            loop {if !controller.snapshot().await.active {break;}tokio::time::sleep(Duration::from_millis(20)).await;}
        }).await.unwrap();controller.disconnect_all(&id).await.unwrap();
    };
    let ((),(),(),first_trace,second_trace)=tokio::join!(monitor,first_actor.unwrap().run(),second_actor.unwrap().run(),
        serve235(&mut first_peer,&mut first_world,ArenaFault235::DuplicateAck,&cancel,first_started,&first_source),
        serve235(&mut second_peer,&mut second_world,ArenaFault235::None,&cancel,second_started,&second_source));
    let state=controller.snapshot().await;assert_eq!(state.rows.len(),2);
    let first=state.rows.iter().find(|row|row.account=="recruit71").unwrap();
    let second=state.rows.iter().find(|row|row.account=="arena315-other").unwrap();
    assert_eq!(first.status,crate::batch::Status::Pending,"{}",first.detail);assert_eq!(first.results[0].kind,Kind::Pending);
    assert_eq!(second.status,crate::batch::Status::Completed,"{}",second.detail);assert_eq!(second.results[0].done,1);
    assert_eq!(first_trace.draws.len(),1);assert_eq!(second_trace.draws.len(),1);
    let rows=states235(&journal);assert_eq!(rows.len(),2);
    let rows=rows.iter().map(|(_,raw)|serde_json::from_str::<Value>(raw).unwrap()).collect::<Vec<_>>();
    assert_eq!(rows.iter().filter(|row|row["state"]=="complete").count(),1);
    assert_eq!(rows.iter().filter(|row|row["state"]!="complete").count(),1);
    for http in [first_http,second_http] {let (remaining,requests)=http.completed();assert_eq!(remaining,0);assert_eq!(requests.len(),3);}
}

#[test]
fn arena315_original_options_keep_absence_zero_false_and_reject_malformed_action_fields() {
    use crate::economic_callers::arena235::ArenaOptions315 as Options;
    assert!(!Options::parse(&json!({})).unwrap().preview());
    for value in [json!({"times":0}),json!({"max_fights":0}),json!({"target_wins":0}),json!({"dry_run":true})] {
        assert!(Options::parse(&value).unwrap().non_consuming());
    }
    assert!(!Options::parse(&json!({"dry_run":false,"is_auto":false,"max_buy":3,"future":{"retain":true}})).unwrap().preview());
    for value in [json!(null),json!({"times":11}),json!({"max_fights":13}),json!({"daily_only":1}),
        json!({"dry_run":"false"}),json!({"is_auto":null}),json!({"pick":"guess"}),json!({"max_buy":4})] {
        assert!(Options::parse(&value).is_err(),"{value}");
    }
}

async fn daily_fixture315()->Fixture {daily_fixture315_profile(false,None).await}
async fn daily_fixture315_profile(preview_sign:bool,server_clock:Option<(u32,Instant)>)->Fixture {
    let first=fixture235(options235(1)).await;
    let Fixture {root,source,accounts,settings,authority,actor,peer,..}=first;drop((authority,actor,peer));
    let saved=settings.snapshot().unwrap();let mut care=saved.care;
    care["daily"]["enabled"]=json!(true);care["daily"]["time"]=json!("00:00");care["daily"]["catch_up"]=json!(true);
    for key in ["gem","goldtouch","exploration","dispatch"] {care[key]["enabled"]=json!(false);}
    care["dispatch"]["idle_enabled"]=json!(false);
    settings.save_care(saved.revision.as_deref(),None,care).unwrap();
    if preview_sign {
        let saved=settings.snapshot().unwrap();
        settings.save_task(saved.revision.as_deref(),"sign",json!({"dry_run":true})).unwrap();
    }
    // These existing attribution/retry fixtures need only the final fifth win.
    // Keep their one-wire assertions with an explicit synthetic four-win history.
    let db=Connection::open(source.join("arena_daily_wins.sqlite3")).unwrap();
    db.execute_batch("CREATE TABLE daily_wins (rid INTEGER NOT NULL, server TEXT NOT NULL, day INTEGER NOT NULL,wins INTEGER NOT NULL,pending INTEGER NOT NULL,PRIMARY KEY (rid, server, day))").unwrap();
    db.execute("INSERT INTO daily_wins VALUES (7,'ns_300',?,4,0)",[(i64::from(NOW)+28800)/86400]).unwrap();drop(db);
    if let Some((epoch,origin))=server_clock {
        Box::pin(Fixture::bind_server_origin315(root,source,accounts,settings,Purpose::Daily,epoch,origin)).await
    } else {
        Fixture::bind(root,source,accounts,settings,Purpose::Daily).await
    }
}

async fn daily315(fault:ArenaFault235) {
    use crate::care::runtime_store::Store as RuntimeStore;
    let Fixture {root,source,accounts,settings,authority,actor,peer,native_started}=daily_fixture315().await;
    let (service,admission,http)=authority.arena315_into_service().await;
    let account_store=AccountStore::new(accounts);let all=account_store.snapshot().unwrap();
    let identity=crate::spending::identity("recruit71","gjx",7,"ns_300").unwrap();
    let day=chrono::DateTime::from_timestamp(i64::from(NOW),0).unwrap()
        .with_timezone(&chrono::FixedOffset::east_opt(28800).unwrap()).format("%Y-%m-%d").to_string();
    let original_other=json!({"daily_day":day,"daily_state":"done","daily_next_at":NOW-1,
        "daily_retry":["sign"],"daily_attempts":1,"daily_attempt_day":day,"daily_blocked":{}});
    let mut ledger=json!({"schema":1,"enabled":true,"roles":{}});
    ledger["roles"][&identity]=json!({"daily_day":day,"daily_state":"done","daily_next_at":NOW-1,
        "daily_retry":["arena","sign"],"daily_attempts":1,"daily_attempt_day":day,"daily_blocked":{}});
    let other_identity=crate::spending::identity("unselected315","gjx",99,"ns_301").unwrap();
    ledger["roles"][&other_identity]=original_other.clone();
    let runtime_path=root.path().join("caretaker.protected");
    fs::write(&runtime_path,crate::credentials::protect(&serde_json::to_vec(&json!({"schema":1,"state":ledger,"pending":null})).unwrap()).unwrap()).unwrap();
    let runtime=RuntimeStore::new(runtime_path).unwrap();let before=runtime.snapshot().unwrap();let saved=settings.snapshot().unwrap();
    let plan=before.plan_native315(&all.accounts,&saved.care,i64::from(NOW)).unwrap().unwrap();
    assert_eq!(plan.kind(),"daily");assert!(plan.native_arena315().unwrap());
    assert_eq!(plan.daily_native_keys315(&identity).unwrap(),vec!["arena"]);
    let selection=account_store.select_batch(all.revision.as_deref(),&plan.account_ids()).unwrap();
    let reservation=runtime.reserve_selected(before.revision.as_deref(),&plan,&selection).unwrap();
    let execution=runtime.bind_daily190(&reservation,&plan,&admission,&selection).unwrap();
    let guard=selection.guard_for(&all.accounts[0].id).unwrap().unwrap();
    let role=crate::login::gateway::Role {rid:7,server_id:"ns_300".into(),name:"Fixture".into(),level:80};
    let owner=execution.select(guard,"recruit71","gjx",&role).unwrap();
    assert!(runtime.bind_daily190(&reservation,&plan,&admission,&selection).is_err());
    assert_eq!(runtime.snapshot().unwrap().ledger.value()["roles"][&identity]["daily_state"],"reserved");
    let (_,selected)=selection.into_iter().next().unwrap();service.recruit180_connected_selected_fixture(selected).await.unwrap();
    let mut peer=peer.unwrap();let mut world=ArenaWorld235::new(1);world.finished=2;let cancel=CancellationToken::new();
    let queued=async {
        let future=service.run_daily_arena315(7,admission.clone(),owner.clone());tokio::pin!(future);
        let result=tokio::select! {biased;result=&mut future=>result,
            _=cancel.cancelled()=>{service.cancel();future.await}};
        service.disconnect().await;result.unwrap()
    };
    let (facts,(),trace)=tokio::join!(queued,actor.unwrap().run(),serve235(&mut peer,&mut world,fault,&cancel,native_started,&source));
    facts.require_daily_owner(&owner).unwrap();assert_eq!(trace.draws.len(),1);
    if fault==ArenaFault235::None {
        assert!(facts.completed()&&facts.daily_complete());owner.report_arena315(&facts).unwrap();
        assert!(owner.report_arena315(&facts).is_err());owner.finish_unstarted315().unwrap();
        let settled=execution.settle(&reservation).unwrap();assert!(settled.pending_id.is_none());
        let row=&settled.ledger.value()["roles"][&identity];assert_eq!(row["daily_state"],"done");
        assert!(row["daily_success_at"].is_null());assert_eq!(row["daily_retry"],json!(["sign"]));
        assert_eq!(settled.ledger.value()["roles"][&other_identity],original_other);
    }else{
        assert!(facts.pending());assert!(owner.report_arena315(&facts).is_err());
        assert!(owner.finish_unstarted315().is_err());assert!(execution.settle(&reservation).is_err());
        let retained=runtime.snapshot().unwrap();assert_eq!(retained.pending_id.as_deref(),Some(reservation.id()));
        assert_eq!(retained.ledger.value()["roles"][&identity]["daily_state"],"reserved");
        let rows=states235(&source.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),1);
        let row:Value=serde_json::from_str(&rows[0].1).unwrap();assert_ne!(row["state"],"complete");
    }
    assert!(!trace.commands.iter().any(|command|[20206,20207,20209].contains(command)));
    assert_eq!(http.completed().0,0);
}

#[tokio::test]
async fn arena315_actual_daily_v2_reservation_settles_native90005_only_and_preserves_other_role_and_retry() {
    daily315(ArenaFault235::None).await;
}

#[tokio::test]
async fn arena315_actual_daily_unknown_ack_preserves_original_runtime_reservation_and_gameplay_pending() {
    daily315(ArenaFault235::CancelAck).await;
}

#[tokio::test]
async fn arena315_actual_timer_coordinator_probes_then_runs_reserved_native_arena_and_closes_sessions() {
    Box::pin(arena315_timer_clock(0)).await;
}

#[tokio::test]
async fn arena315_actual_timer_coordinator_refuses_backward_worker_clock_without_challenge() {
    Box::pin(arena315_timer_clock(30)).await;
}

async fn arena315_timer_clock(worker_lag:u32) {
    use crate::care::runtime_store::Store as RuntimeStore;
    let origin=Instant::now();
    let worker_epoch=NOW.checked_sub(worker_lag).unwrap();
    let probe=Box::pin(daily_fixture315_profile(true,Some((NOW,origin)))).await;
    let worker=Box::pin(daily_fixture315_profile(true,Some((worker_epoch,origin)))).await;
    assert_eq!(probe.native_started,worker.native_started);
    // Current timers execute the original V8 producer chain. The saved sign
    // preview is queried through its actual native producer and stays retryable;
    // the final Arena win runs normally. Retain an original finalization fence
    // so this partial retry cannot issue quest/chest claims or earn full credit.
    let runtime_path=probe.root.path().join("caretaker.protected");
    let identity=crate::spending::identity("recruit71","gjx",7,"ns_300").unwrap();
    let day=chrono::DateTime::from_timestamp(i64::from(NOW),0).unwrap().with_timezone(&chrono::FixedOffset::east_opt(28800).unwrap()).format("%Y-%m-%d").to_string();
    let mut initial=json!({"schema":1,"enabled":true,"roles":{}});
    initial["roles"][&identity]=json!({"daily_day":day,"daily_state":"done","daily_next_at":NOW-1,
        "daily_retry":["arena","sign"],"daily_attempts":1,"daily_attempt_day":day,
        "daily_finalization_blocked":true,"daily_blocked":{"recruit":"Arena-focused saved exclusion"}});
    fs::write(&runtime_path,crate::credentials::protect(&serde_json::to_vec(&json!({"schema":1,"state":initial,"pending":null})).unwrap()).unwrap()).unwrap();
    let runtime=RuntimeStore::new(runtime_path).unwrap();
    let request=crate::batch::CaretakerRequest {accounts:AccountStore::new(probe.accounts.clone()),settings:probe.settings.clone(),
        runtime:runtime.clone(),reward_journal:probe.root.path().join("free-rewards-v1.sqlite3")};
    let journal=probe.source.join("diamond_spending.sqlite3");
    let Fixture {root:_probe_root,source:probe_source,authority:probe_authority,actor:probe_actor,peer:probe_peer,native_started:probe_started,..}=probe;
    let Fixture {root:_worker_root,source:worker_source,authority:worker_authority,actor:worker_actor,peer:worker_peer,native_started:worker_started,..}=worker;
    let (probe_service,_,probe_http)=probe_authority.arena315_into_service().await;
    let (worker_service,_,worker_http)=worker_authority.arena315_into_service().await;
    // A separate policy check belongs to each real V8 step, with the same
    // cached original license rather than a fabricated third license response.
    if worker_lag==0 {worker_http.repeat_first_pending_for_fixture(1);}
    let controller=crate::batch::Controller::daily190_connected_timer_shared_clock315(vec![probe_service,worker_service],vec![]);
    let id=controller.start_caretaker(request).unwrap();
    let mut probe_peer=probe_peer.unwrap();let mut worker_peer=worker_peer.unwrap();
    let mut probe_world=ArenaWorld235::new(1);let mut worker_world=ArenaWorld235::new(1);
    worker_world.now=worker_epoch;
    worker_world.finished=2;worker_world.sign_preview=true;
    let cancel=CancellationToken::new();
    let monitor=async {
        tokio::time::timeout(Duration::from_secs(90),async {
            loop {let state=controller.caretaker_snapshot().unwrap();assert!(state.error.is_none(),"{:?}",state.error);
                if state.completed_rounds>=1 {break;}
                tokio::time::sleep(Duration::from_millis(20)).await;}
        }).await.unwrap();
        controller.stop_caretaker(&id).await.unwrap();
    };
    let ((),(),(),probe_trace,worker_trace)=tokio::join!(monitor,probe_actor.unwrap().run(),worker_actor.unwrap().run(),
        serve235(&mut probe_peer,&mut probe_world,ArenaFault235::None,&cancel,probe_started,&probe_source),
        serve235(&mut worker_peer,&mut worker_world,ArenaFault235::None,&cancel,worker_started,&worker_source));
    assert!(probe_trace.draws.is_empty());assert!(probe_trace.commands.iter().all(|command|*command==1199));
    let batch=controller.snapshot().await;
    let plan_time=probe_trace.clock_replies.last().unwrap();
    let worker_time=worker_trace.clock_replies.first().unwrap();
    if worker_lag!=0 {
        assert!(worker_time<plan_time,"probe={plan_time} worker={worker_time}");
        assert!(worker_trace.draws.is_empty()&&worker_trace.commands.iter().all(|command|*command==1199));
        assert_eq!(batch.rows.len(),1);let row=&batch.rows[0];
        assert_eq!(row.status,crate::batch::Status::Failed);
        assert_eq!(row.results.len(),1);let failure=&row.results[0];
        assert_eq!(failure.task,"actchain");assert_eq!(failure.kind,Kind::Failed);assert_eq!(failure.done,0);
        assert_eq!(failure.detail,"托管记录或角色资料无效，未生成执行计划");
        assert!(row.remaining.iter().any(|key|key=="arena"));
        assert!(runtime.snapshot().unwrap().ledger.value()["roles"][&identity]["daily_success_at"].is_null());
        for http in [probe_http,worker_http] {let (remaining,requests)=http.completed();assert_eq!((remaining,requests.len()),(0,2));}
        return;
    }
    assert!(worker_time>=plan_time,"probe={plan_time} worker={worker_time}");
    assert_eq!(worker_trace.draws.len(),1,"{}",serde_json::to_string(&batch.rows).unwrap());
    assert_eq!(states235(&journal).len(),1);
    assert!(worker_trace.commands.contains(&14100));
    assert!(!worker_trace.commands.iter().any(|command|[14101,10406,20301].contains(command)));
    let row=&batch.rows[0];
    assert_eq!(row.status,crate::batch::Status::Incomplete,"{}",row.detail);
    assert!(row.results.iter().any(|result|result.task=="sign"&&result.kind==Kind::Queried));
    assert!(row.results.iter().any(|result|result.task=="arena"&&result.done==1));
    let finished=runtime.snapshot().unwrap();assert!(finished.pending_id.is_none());assert!(!finished.is_enabled());
    let identity=crate::spending::identity("recruit71","gjx",7,"ns_300").unwrap();
    let row=&finished.ledger.value()["roles"][identity];assert_eq!(row["daily_state"],"done");
    assert!(!row["daily_retry"].as_array().unwrap().iter().any(|key|key=="arena"));
    assert!(row["daily_retry"].as_array().unwrap().iter().any(|key|key=="sign"));assert!(row["daily_success_at"].is_null());
    for (http,expected) in [(probe_http,2),(worker_http,3)] {
        let (remaining,requests)=http.completed();assert_eq!(remaining,0);assert_eq!(requests.len(),expected);
    }
}

#[path="arena_daily_profile_tests.rs"]
mod arena_completion_tests;
