use super::*;
use crate::scheduler::{Controller as Scheduler, Edit, Store as Plans};

#[tokio::test(flavor = "current_thread")]
async fn scheduler_foreground_batch_keeps_the_original_saved_connection() {
    use crate::batch::{Controller as Batch, Mode, Request, Status};
    use crate::scheduler::Target;

    let library = Library::new(Channel::Gjx);
    let (source, original_state, original_lock) = free_alias_source(&library, false);
    let execution = free_alias_execution(&library, &source);
    let accounts = library.store.snapshot().unwrap();
    let selected = library.store.select_batch(accounts.revision.as_deref(), std::slice::from_ref(&library.id)).unwrap();
    let disconnected = Arc::new(LoginService::with_lease_root(library.leases.clone()).unwrap());
    assert!(Batch::with_scheduler_foreground(disconnected, &selected).is_err());

    let (foreground, generation, peer) = free_alias_login(&library, FREE_ALIAS_NOW).await;
    let foreground = Arc::new(foreground);
    let revision = foreground.operation_revision();
    let batch = Batch::with_scheduler_foreground(foreground.clone(), &selected).unwrap();

    let plans = Plans::new(library._dir.path().join("scheduler-v1.json"));
    let at = i64::from(FREE_ALIAS_NOW);
    let keys = vec!["sign".into()];
    let saved = plans.save(None, Edit {
        id: None, name: "Foreground schedule".into(), enabled: false,
        mode: "interval".into(), time: "08:00".into(), interval_min: 5,
        days: vec![0, 1, 2, 3, 4, 5, 6], tasks: keys.clone(),
        account_ids: vec![library.id.clone()], timezone_offset_seconds: 28800, catch_up: false,
    }, at).unwrap();
    let reservation = plans.reserve(saved.revision.as_deref(), &saved.rows[0].id, vec![Target {
        account_id: library.id.clone(), rid: library.role.rid, server_id: library.role.server_id.clone(),
    }], at, true).unwrap();
    let admitted = execution.for_scheduler(&reservation);
    let id = batch.start(Request {
        accounts: selected, mode: Mode::Tasks, concurrency: 1, keys: keys.clone(),
        admission: admitted.clone(),
    }).unwrap();
    plans.accepted(&reservation, &id, at).unwrap();
    let settled = tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            let view = batch.snapshot().await;
            if !view.active { break view; }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }).await.unwrap();
    assert_eq!(settled.rows[0].status, Status::Completed, "{}", settled.rows[0].detail);
    assert!(settled.rows[0].history_id.is_some());
    assert!(!settled.holds_sessions);
    let live = foreground.snapshot().await;
    assert!(live.connected);
    assert_eq!(live.generation, generation);

    let current = foreground.operation_revision();
    let stopped = CancellationToken::new();
    stopped.cancel();
    let refuse = |stamp, cancel| foreground.run_scheduler_foreground(
        keys.clone(), generation, stamp, library.role.clone(), admitted.clone(), &library.id, cancel,
    );
    assert!(matches!(refuse(current, stopped).await, Err(error) if error.contains("已停止")));
    assert!(matches!(refuse(revision, CancellationToken::new()).await, Err(error) if error.contains("已变化")));
    assert_eq!(foreground.operation_revision(), current);
    assert!(foreground.snapshot().await.connected);

    foreground.disconnect().await;
    assert_eq!(peer.await.unwrap().into_iter().filter(|cmd| *cmd == 14101).count(), 1);
    assert_eq!(std::fs::read(source.join("unattended.json")).unwrap(), original_state);
    assert_eq!(std::fs::read(source.join("unattended.lock")).unwrap(), original_lock);
}

#[tokio::test(flavor = "current_thread")]
async fn scheduler_imported_foreground_plan_runs_from_the_normal_due_entry() {
    let library = Library::new(Channel::Gjx);
    let data = library._dir.path();
    let (source, _, _) = free_alias_source(&library, false);
    let legacy = source.join("schedule.json");
    let original = serde_json::to_vec(&json!([{
        "id": "legacy-foreground", "name": "Saved schedule", "enabled": true,
        "mode": "interval", "time": "08:00", "interval_min": 5,
        "days": [0, 1, 2, 3, 4, 5, 6], "tasks": ["sign"], "accounts": [ACCOUNT],
        "catch_up": true, "last_run": 0, "last_date": "", "run_count": 0,
    }])).unwrap();
    std::fs::write(&legacy, &original).unwrap();
    let settings_path = data.join("settings-v1.protected");
    crate::settings::Store::new(settings_path.clone()).import_folder(None, &source).unwrap();

    let scheduler = Scheduler::default();
    scheduler.initialize(data.into(), library.leases.clone()).unwrap();
    scheduler.bind_current(vec![library.id.clone()]).unwrap();
    scheduler.test_batch(crate::batch::Controller::scheduler_native_service_fixture(
        service(&library, origin_staged::Transport::new(vec![])),
    ));
    let imported = scheduler.import_legacy(None).unwrap();
    let id = "legacy-foreground";
    assert!(imported.rows[0].follows_foreground);
    let before = std::fs::read(data.join("scheduler-v1.json")).unwrap();
    let accounts = std::fs::read(&library.path).unwrap();
    let settings = std::fs::read(&settings_path).unwrap();
    let at = i64::from(FREE_ALIAS_NOW);
    scheduler.tick_at(at, None, false).await.unwrap();
    let offline = scheduler.snapshot().await.unwrap();
    assert!(offline.manual_targets.is_empty() && !offline.active);
    assert_eq!(std::fs::read(data.join("scheduler-v1.json")).unwrap(), before);

    let (foreground, generation, peer) = free_alias_login(&library, FREE_ALIAS_NOW).await;
    let foreground = Arc::new(foreground);
    scheduler.bind_foreground_service(foreground.clone()).unwrap();
    let matching = scheduler.snapshot().await.unwrap();
    assert_eq!(matching.manual_targets[id][0].account_id, library.id);
    scheduler.tick_at(at, None, false).await.unwrap();
    let settled = tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            let view = scheduler.snapshot().await.unwrap();
            if !view.active { break view.profiles; }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }).await.unwrap();
    let row = &settled.rows[0];
    assert_eq!(row.last_trigger.as_deref(), Some("due"));
    assert_eq!(row.last_result, "completed", "{}", row.last_detail);
    assert_eq!(row.run_count, 1);
    assert!(row.last_runs[0].history_id.is_some());
    let current = foreground.snapshot().await;
    assert!(current.connected && current.generation == generation);
    foreground.disconnect().await;
    assert_eq!(peer.await.unwrap().into_iter().filter(|cmd| *cmd == 14101).count(), 1);
    assert_eq!(std::fs::read(&legacy).unwrap(), original);
    assert_eq!(std::fs::read(&library.path).unwrap(), accounts);
    assert_eq!(std::fs::read(settings_path).unwrap(), settings);
}

#[tokio::test(flavor = "current_thread")]
async fn scheduler_local_workspace_due_preserves_confirmed_prefix_and_pending_after_restart() {
    use crate::free_rewards::Kind;

    let library = Library::new(Channel::Gjx);
    let alias = add_free_alias(&library, "scheduled-alias", &library.role, true);
    let data = library._dir.path();
    let settings_path = data.join("settings-v1.protected");
    let settings = crate::settings::Store::new(settings_path.clone());
    let saved = settings.create_local_workspace(None).unwrap();
    let keys = vec!["sign".to_owned(), "mail".to_owned(), "online".to_owned()];
    let mut revision = saved.revision;
    for key in &keys {
        let saved = settings.save_task(revision.as_deref(), key, json!({"dry_run": false})).unwrap();
        revision = saved.revision;
    }
    let before = [std::fs::read(&library.path).unwrap(), std::fs::read(&settings_path).unwrap()];
    let plans_path = data.join("scheduler-v1.json");
    let plans = Plans::new(plans_path.clone());
    let at = i64::from(FREE_ALIAS_NOW);
    let edit = Edit {
        id: None, name: "Scheduled local workspace".into(), enabled: true,
        mode: "interval".into(), time: "08:00".into(), interval_min: 5,
        days: vec![0, 1, 2, 3, 4, 5, 6], tasks: keys,
        account_ids: vec![library.id.clone()], timezone_offset_seconds: 28800, catch_up: false,
    };
    let saved = plans.save(None, edit.clone(), at).unwrap();
    let first = saved.rows[0].id.clone();
    assert!(saved.rows[0].due);

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut stages = query_stages(listener.local_addr().unwrap(), &library.role, Channel::Gjx);
    stages.extend([policy(), policy(), policy()]);
    let peer = free_alias_gateway_with_scenario(
        listener, library.role.clone(), FREE_ALIAS_NOW, FreeAliasScenario::LostMailAck,
    );
    let scheduler = Scheduler::default();
    scheduler.initialize(data.into(), library.leases.clone()).unwrap();
    scheduler.test_batch(crate::batch::Controller::scheduler_native_service_fixture(
        service(&library, origin_staged::Transport::new(stages)),
    ));
    scheduler.tick_at(at, None, false).await.unwrap();
    let settled = tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            let view = scheduler.snapshot().await.unwrap();
            if !view.active { break view.profiles; }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }).await.unwrap();
    let observed = peer.await.unwrap();
    assert_eq!(observed.into_iter().filter(|cmd| matches!(*cmd, 14101 | 10802 | 10926))
        .collect::<Vec<_>>(), [14101, 10802]);
    assert_eq!(settled.rows[0].id, first);
    assert_eq!(settled.rows[0].last_trigger.as_deref(), Some("due"));
    assert_eq!(settled.rows[0].run_count, 1);
    assert_eq!(settled.rows[0].last_result, "pending");
    let runs = &settled.rows[0].last_runs;
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].account_id, library.id);
    assert_eq!((runs[0].rid, &runs[0].server_id), (library.role.rid, &library.role.server_id));
    let history = crate::history::Store::new(&data.join("run-history-v1.sqlite3"))
        .get(runs[0].history_id.as_deref().unwrap()).unwrap().unwrap();
    assert_eq!(history.results[0].kind, Kind::Completed);
    assert_eq!(history.results[0].task, "sign");
    assert!(history.remaining.iter().any(|task| task == "online"));
    assert_eq!(history.verification.len(), 1);
    assert_eq!(history.verification[0].task, "mail");
    assert!(history.verification[0].write_result_unknown);
    let journal = data.join("free-rewards-v1.sqlite3");
    {
        let db = rusqlite::Connection::open_with_flags(&journal, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        let rows = db.prepare("SELECT task, state FROM free_reward_receipts ORDER BY rowid").unwrap()
            .query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))).unwrap()
            .collect::<rusqlite::Result<Vec<_>>>().unwrap();
        assert_eq!(rows, [
            ("sign".to_owned(), "confirmed".to_owned()),
            ("mail".to_owned(), "attempted".to_owned()),
        ]);
    }

    let tomorrow = at + 86_400;
    let saved = plans.save(settled.revision.as_deref(), Edit {
        account_ids: vec![alias], name: "Same role alias".into(), ..edit
    }, tomorrow).unwrap();
    let alias_id = &saved.rows[1].id;
    let retained = std::fs::read(&plans_path).unwrap();
    let receipts = std::fs::read(&journal).unwrap();
    let restarted = Scheduler::default();
    restarted.initialize(data.into(), library.leases.clone()).unwrap();
    let refused = restarted.tick_at(tomorrow, Some(alias_id), true).await.unwrap_err();
    assert!(refused.contains("同一角色"), "{refused}");
    assert_eq!(std::fs::read(&plans_path).unwrap(), retained);
    assert_eq!(std::fs::read(&journal).unwrap(), receipts);
    assert_eq!([std::fs::read(&library.path).unwrap(), std::fs::read(&settings_path).unwrap()], before);
    assert!(!data.join("legacy").join("task_params.json").exists());
}

#[tokio::test(flavor = "current_thread")]
async fn scheduler_blocks_saved_manual_spending_before_due_or_manual_reservation() {
    for (key, options) in [
        ("recruit", json!({"allow_gold":true,"high_times":1,"dry_run":false})),
        ("helper", json!({"tower_sweep":1,"dj_2":false,"dj_3":false,"dry_run":false})),
    ] {
        let library = Library::new(Channel::Gjx);
        let data = library._dir.path();
        let settings_path = data.join("settings-v1.protected");
        let settings = crate::settings::Store::new(settings_path.clone());
        let saved = settings.create_local_workspace(None).unwrap();
        settings.save_task(saved.revision.as_deref(), key, options).unwrap();
        let account_and_settings = [std::fs::read(&library.path).unwrap(), std::fs::read(&settings_path).unwrap()];
        let plans_path = data.join("scheduler-v1.json");
        let at = i64::from(FREE_ALIAS_NOW);
        let saved = Plans::new(plans_path.clone()).save(None, Edit {
            id: None, name: "Needs manual spending confirmation".into(), enabled: true,
            mode: "interval".into(), time: "08:00".into(), interval_min: 5,
            days: vec![0, 1, 2, 3, 4, 5, 6], tasks: vec![key.into()],
            account_ids: vec![library.id.clone()], timezone_offset_seconds: 28800, catch_up: false,
        }, at).unwrap();
        let id = &saved.rows[0].id;
        assert!(saved.rows[0].due);
        let before = std::fs::read(&plans_path).unwrap();

        let scheduler = Scheduler::default();
        scheduler.initialize(data.into(), library.leases.clone()).unwrap();
        let http = origin_staged::Transport::new(vec![]);
        scheduler.test_batch(crate::batch::Controller::scheduler_native_service_fixture(
            service(&library, http.clone()),
        ));
        scheduler.tick_at(at, None, false).await.unwrap();
        let due = scheduler.snapshot().await.unwrap();
        assert!(due.error.unwrap().contains("单次手动确认"), "{key}");
        assert!(due.runs.is_empty());

        let refused = scheduler.run_once(id, saved.revision.as_deref().unwrap(), &due.manual_targets[id]).await.unwrap_err();
        assert!(refused.contains("单次手动确认"), "{key}: {refused}");
        assert!(http.completed().1.is_empty());
        assert_eq!(std::fs::read(&plans_path).unwrap(), before);
        assert_eq!([std::fs::read(&library.path).unwrap(), std::fs::read(&settings_path).unwrap()], account_and_settings);
        assert!(!data.join("free-rewards-v1.sqlite3").exists());
        assert!(!data.join("diamond_spending.sqlite3").exists());
    }
}

#[tokio::test(flavor = "current_thread")]
async fn scheduler_generation_change_during_preflight_never_reserves_old_bindings() {
    use crate::migration::generation::{Exclusive, Staged};
    use std::sync::atomic::{AtomicUsize, Ordering};

    let library = Library::new(Channel::Gjx);
    let data = library._dir.path();
    let settings = crate::settings::Store::new(data.join("settings-v1.protected"));
    settings.create_local_workspace(None).unwrap();
    let old_path = data.join("scheduler-v1.json");
    let at = i64::from(FREE_ALIAS_NOW);
    let saved = Plans::new(old_path.clone()).save(None, Edit {
        id: None, name: "Original generation".into(), enabled: false,
        mode: "interval".into(), time: "08:00".into(), interval_min: 5,
        days: vec![0, 1, 2, 3, 4, 5, 6], tasks: vec!["sign".into()],
        account_ids: vec![library.id.clone()], timezone_offset_seconds: 28800, catch_up: false,
    }, at).unwrap();
    let id = &saved.rows[0].id;
    let scheduler = Scheduler::default();
    scheduler.initialize(data.into(), library.leases.clone()).unwrap();
    let expected = scheduler.snapshot().await.unwrap().manual_targets.remove(id).unwrap();
    let original = std::fs::read(&old_path).unwrap();
    let next = data.to_owned();
    let copied_plan = original.clone();
    let calls = AtomicUsize::new(0);
    scheduler.set_host_admission(Arc::new(move || {
        if calls.fetch_add(1, Ordering::SeqCst) == 2 {
            let guard = Exclusive::acquire(&next)?;
            let staged = Staged::new(&guard)?;
            staged.write("data/scheduler-v1.json", &copied_plan)?;
            staged.commit(vec![], || Ok(()))?;
        }
        Ok(())
    })).unwrap();
    let error = scheduler.run_once(id, saved.revision.as_deref().unwrap(), &expected).await.unwrap_err();
    assert!(error.contains("定时数据目录已变化"), "{error}");
    let active = crate::migration::generation::folder(data).unwrap();
    assert_ne!(active, data);
    assert_eq!(std::fs::read(&old_path).unwrap(), original);
    assert_eq!(std::fs::read(active.join("scheduler-v1.json")).unwrap(), original);
    let view = scheduler.snapshot().await.unwrap();
    assert!(!view.active);
    assert!(view.manual_targets.is_empty());
}

#[tokio::test(flavor="current_thread")]
async fn scheduler_current_target_changed_after_selection_cannot_reach_reservation(){
    let library=Library::new(Channel::Gjx);
    let (source,_,_)=free_alias_source(&library,false);
    crate::settings::Store::new(library._dir.path().join("settings-v1.protected")).import_folder(None,&source).unwrap();
    let path=library._dir.path().join("scheduler-v1.json");
    let plans=Plans::new(path.clone());
    let rows=plans.save(None,Edit{id:None,name:"Follow current".into(),enabled:false,mode:"interval".into(),
        time:"08:00".into(),interval_min:5,days:vec![0,1,2,3,4,5,6],tasks:vec!["sign".into()],account_ids:vec![],
        timezone_offset_seconds:28800,catch_up:false},FREE_ALIAS_NOW as i64).unwrap();
    let native=Scheduler::default();native.initialize(library._dir.path().into(),library.leases.clone()).unwrap();
    native.bind_current(vec![library.id.clone()]).unwrap();
    let id=&rows.rows[0].id;let observed=native.snapshot().await.unwrap().manual_targets.remove(id).unwrap();
    let before=std::fs::read(&path).unwrap();
    let owner=native.clone();let calls=Arc::new(std::sync::atomic::AtomicUsize::new(0));let entered=calls.clone();
    native.set_host_admission(Arc::new(move||{
        // Third dispatch admission: account selection has completed, reserve hasn't.
        if entered.fetch_add(1,std::sync::atomic::Ordering::SeqCst)==2{owner.bind_current(vec![])?;}
        Ok(())
    })).unwrap();
    let result=native.run_once(id,rows.revision.as_deref().unwrap(),&observed).await;
    native.set_host_admission(Arc::new(||Ok(()))).unwrap();
    assert!(result.unwrap_err().contains("定时需要当前已选择"));assert!(calls.load(std::sync::atomic::Ordering::SeqCst)>=3);
    assert_eq!(std::fs::read(&path).unwrap(),before);
    let last=native.snapshot().await.unwrap();assert!(!last.active&&last.runs.is_empty()&&last.current_account_ids.is_empty());
}

#[tokio::test(flavor="current_thread")]
async fn scheduler_manual_dispatch_and_stop_belong_to_rendered_profile_and_exact_batch() {
    let library = Library::new(Channel::Gjx);
    let (source, _, _) = free_alias_source(&library, false);
    let settings = crate::settings::Store::new(library._dir.path().join("settings-v1.protected"));
    settings.import_folder(None, &source).unwrap();
    let path = library._dir.path().join("scheduler-v1.json");
    let plans = Plans::new(path.clone());
    let edit = Edit {id: None, name:"Original schedule".into(), enabled:false, mode:"interval".into(),
        time:"08:00".into(), interval_min:5, days:vec![0,1,2,3,4,5,6], tasks:vec!["sign".into()],
        account_ids:vec![library.id.clone()], timezone_offset_seconds:28800, catch_up:false};
    let original = plans.save(None, edit.clone(), FREE_ALIAS_NOW as i64).unwrap();
    let id = original.rows[0].id.clone();
    let revised = plans.save(original.revision.as_deref(), Edit {
        id: Some(id.clone()), name:"Edited schedule".into(), ..edit
    }, FREE_ALIAS_NOW as i64).unwrap();
    let native = Scheduler::default();
    native.initialize(library._dir.path().into(), library.leases.clone()).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    let planned=native.snapshot().await.unwrap().manual_targets.remove(&id).unwrap();
    assert_eq!(planned,vec![crate::scheduler::Target{account_id:library.id.clone(),rid:library.role.rid,server_id:library.role.server_id.clone()}]);
    for stale in ["", original.revision.as_deref().unwrap()] {
        assert!(native.run_once(&id,stale,&planned).await.unwrap_err().contains("定时计划已变化"));
    }
    let revision=revised.revision.as_deref().unwrap();
    for which in ["none","account","rid","server","duplicate"]{
        let mut wrong=planned.clone();match which{"none"=>wrong.clear(),"account"=>wrong[0].account_id.push('X'),"rid"=>wrong[0].rid+=1,"server"=>wrong[0].server_id="ns_301".into(),_=>wrong.push(planned[0].clone())};
        assert!(native.run_once(&id,revision,&wrong).await.unwrap_err().contains("核对运行目标"));assert_eq!(std::fs::read(&path).unwrap(),bytes);
    }
    let mut changed=library.role.clone();changed.rid+=10;let account_revision=library.store.snapshot().unwrap().revision;
    let rebind=library.store.bind(account_revision.as_deref(),&library.id,ACCOUNT,Channel::Gjx,(&changed).into()).unwrap();
    assert_ne!(native.snapshot().await.unwrap().manual_targets[&id],planned);
    assert!(native.run_once(&id,revision,&planned).await.unwrap_err().contains("核对运行目标"));
    library.store.bind(rebind.revision.as_deref(),&library.id,ACCOUNT,Channel::Gjx,(&library.role).into()).unwrap();
    assert_eq!(std::fs::read(&path).unwrap(),bytes);
    let mut revision = revised.revision.unwrap();
    let mut prior = String::new();
    for _ in 0..2 {
        let gate = Pause::new();
        let mut first = policy();
        first.pause = Some(gate.clone());
        let http = origin_staged::Transport::new(vec![first]);
        native.test_batch(crate::batch::Controller::scheduler_native_service_fixture(service(&library,http.clone())));
        native.run_once(&id,&revision,&planned).await.unwrap();
        gate.wait().await;
        let active = native.snapshot().await.unwrap();
        let current = active.runs[0].batch.run_id.clone().unwrap();
        assert_ne!(current,prior);
        let reserved_bytes = std::fs::read(&path).unwrap();
        assert!(native.stop(&id,&prior).is_err());
        assert!(!native.snapshot().await.unwrap().runs[0].batch.stopping);
        assert_eq!(std::fs::read(&path).unwrap(),reserved_bytes);
        native.stop(&id,&current).unwrap();
        gate.release();
        let final_view = tokio::time::timeout(Duration::from_secs(15),async {
            loop {let view=native.snapshot().await.unwrap();if !view.active{return view;}tokio::time::sleep(Duration::from_millis(15)).await;}
        }).await.unwrap();
        assert_eq!(final_view.profiles.rows[0].last_result,"cancelled");
        let reopened=Plans::new(path.clone()).snapshot(FREE_ALIAS_NOW as i64).unwrap();
        let results=&reopened.rows[0].last_runs;
        assert_eq!(results.len(),1);
        assert_eq!(results[0].account_id,library.id);
        assert_eq!(results[0].status,"cancelled");
        let record_path=library._dir.path().join("run-history-v1.sqlite3");
        let execution=crate::history::Store::new(&record_path)
            .get(results[0].history_id.as_deref().expect("accepted account failed before gameplay")).unwrap().unwrap();
        assert_eq!(execution.role.rid,results[0].rid);
        assert_eq!(execution.role.server_id,results[0].server_id);
        assert_eq!(execution.resources_queried,results[0].resources_queried);
        assert_eq!(http.completed().1.len(),1);
        revision=final_view.profiles.revision.unwrap();
        prior=current;
    }
}

#[tokio::test(flavor="current_thread")]
async fn scheduler_legacy_route_waits_for_the_saved_foreground_and_keeps_it_open() {
    let library=Library::new(Channel::Gjx);
    let (source,old_state,old_lock)=free_alias_source(&library,false);
    let data=library._dir.path();
    let settings_path=data.join("settings-v1.protected");
    std::fs::write(source.join("gui_state.json"),br#"{"checked":["sign"]}"#).unwrap();
    crate::settings::Store::new(settings_path.clone()).import_folder(None,&source).unwrap();
    let original=serde_json::to_vec(&json!({"schedules":[
        {"id":"follows-session","enabled":true,"mode":"interval","interval_min":5},
        {"id":"requires-other","enabled":false,"accounts":["not-the-current-account"]},
    ]})).unwrap();
    let old_plan=source.join("schedule.json");
    std::fs::write(&old_plan,&original).unwrap();

    let scheduler=Scheduler::default();
    scheduler.initialize(data.into(),library.leases.clone()).unwrap();
    scheduler.import_if_present().unwrap();
    scheduler.bind_current(vec![library.id.clone()]).unwrap();
    let path=data.join("scheduler-v1.json");
    let before=[std::fs::read(&path).unwrap(),std::fs::read(&library.path).unwrap(),std::fs::read(&settings_path).unwrap()];
    let at=i64::from(FREE_ALIAS_NOW);
    scheduler.tick_at(at,None,false).await.unwrap();
    assert!(scheduler.snapshot().await.unwrap().manual_targets.is_empty());
    assert_eq!(std::fs::read(&path).unwrap(),before[0]);

    let (foreground,generation,peer)=free_alias_login(&library,FREE_ALIAS_NOW).await;
    let foreground=Arc::new(foreground);
    scheduler.bind_foreground_service(foreground.clone()).unwrap();
    let busy=foreground.begin().unwrap();
    scheduler.tick_at(at,None,false).await.unwrap();
    assert!(scheduler.snapshot().await.unwrap().manual_targets.is_empty());
    assert_eq!(std::fs::read(&path).unwrap(),before[0]);
    foreground.finish(&busy);

    let ready=scheduler.snapshot().await.unwrap();
    let target=ready.manual_targets.get("follows-session").unwrap();
    assert_eq!(target[0].account_id,library.id);
    assert!(!ready.manual_targets.contains_key("requires-other"));
    let error=scheduler.run_once("requires-other",ready.profiles.revision.as_deref().unwrap(),target).await.unwrap_err();
    assert!(error.contains("指定账号"),"{error}");
    assert_eq!(std::fs::read(&path).unwrap(),before[0]);

    scheduler.tick_at(at,None,false).await.unwrap();
    let ended=tokio::time::timeout(Duration::from_secs(15),async {
        loop {
            let view=scheduler.snapshot().await.unwrap();
            if !view.active {break view;}
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }).await.unwrap();
    let plan=&ended.profiles.rows[0];
    assert_eq!(plan.last_result,"completed","{}",plan.last_detail);
    assert_eq!(plan.last_trigger.as_deref(),Some("due"));
    assert_eq!(plan.run_count,1);
    assert_eq!(plan.last_runs[0].account_id,library.id);
    assert!(plan.last_runs[0].history_id.is_some());
    let live=foreground.snapshot().await;
    assert!(live.connected);
    assert_eq!(live.generation,generation);
    foreground.disconnect().await;
    assert_eq!(peer.await.unwrap().into_iter().filter(|cmd|*cmd==14101).count(),1);

    assert_eq!(std::fs::read(&library.path).unwrap(),before[1]);
    assert_eq!(std::fs::read(settings_path).unwrap(),before[2]);
    assert_eq!(std::fs::read(old_plan).unwrap(),original);
    assert_eq!(std::fs::read(source.join("unattended.json")).unwrap(),old_state);
    assert_eq!(std::fs::read(source.join("unattended.lock")).unwrap(),old_lock);
}
