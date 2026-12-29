//! Actual DAILY owner/service/Actor/TCP/SQLite cases with adversarial manual goals.
use super::*;
use crate::arena235_domain::execution::ExecutionGoals235;

#[derive(Clone, Copy)]
enum Case { Conflicting, Zero, NoAttempts, Refresh, AlreadyDone, Mixed }

fn manual(case: Case) -> Value {
    let mut options = options235(if matches!(case, Case::Zero) { 0 } else { 1 });
    options["target_wins"] = json!(if matches!(case, Case::Zero) { 0 } else { 1 });
    options["max_fights"] = json!(if matches!(case, Case::Zero) { 0 } else { 1 });
    options["daily_five"] = json!(false);
    options["daily_only"] = json!(true);
    options["max_buy"] = json!(1);
    options["future"] = json!({"retain":"original"});
    options
}

#[tokio::test]
async fn arena_completion_daily_conflicting_manual_goals_confirm_exactly_five_wins_without_purchase() {
    run_case(Case::Conflicting).await;
}

#[tokio::test]
async fn arena_completion_daily_zero_manual_goals_do_not_trigger_manual_non_consuming_shortcut() {
    run_case(Case::Zero).await;
}

#[tokio::test]
async fn arena_completion_daily_without_attempts_never_inherits_funded_manual_purchase_limit() {
    run_case(Case::NoAttempts).await;
}

#[tokio::test]
async fn arena_completion_daily_refresh_keeps_versioned_profile_after_native_participation_completes() {
    run_case(Case::Refresh).await;
}

#[tokio::test]
async fn arena_completion_daily_confirmed_legacy_five_wins_and_native_daily_complete_never_replay() {
    run_case(Case::AlreadyDone).await;
}

#[tokio::test]
async fn arena_completion_daily_two_losses_then_five_confirmed_wins_use_owned_tickets_without_purchase() {
    run_case(Case::Mixed).await;
}

#[inline(never)]
fn run_case(case: Case) -> std::pin::Pin<Box<dyn std::future::Future<Output=()>>> {
    Box::pin(run_case_inner(case))
}

async fn run_case_inner(case: Case) {
    use crate::care::runtime_store::Store as RuntimeStore;
    let original = manual(case);
    let first = fixture235(original.clone()).await;
    let Fixture { root, source, accounts, settings, authority, actor, peer, .. } = first;
    drop((authority, actor, peer));
    let saved = settings.snapshot().unwrap();
    let mut care = saved.care;
    care["daily"]["enabled"] = json!(true);
    care["daily"]["time"] = json!("00:00");
    care["daily"]["catch_up"] = json!(true);
    for key in ["gem", "goldtouch", "exploration", "dispatch"] { care[key]["enabled"] = json!(false); }
    care["dispatch"]["idle_enabled"] = json!(false);
    care["spending"]["reserve"] = json!(0);
    care["spending"]["day_limit"] = json!(1000);
    care["spending"]["categories"]["other"] = json!(20);
    settings.save_care(saved.revision.as_deref(), None, care).unwrap();
    let saved = settings.snapshot().unwrap();
    let revision = saved.revision.clone();
    let protected_before = fs::read(root.path().join("settings.protected")).unwrap();
    let original_source = fs::read(source.join("task_params.json")).unwrap();
    // New five-battle cases start at zero. A separate no-replay case explicitly
    // models an already confirmed five-win legacy history before binding.
    assert!(!source.join("arena_daily_wins.sqlite3").exists());
    if matches!(case, Case::AlreadyDone) {
        let db = Connection::open(source.join("arena_daily_wins.sqlite3")).unwrap();
        db.execute_batch("CREATE TABLE daily_wins (rid INTEGER NOT NULL, server TEXT NOT NULL, day INTEGER NOT NULL,wins INTEGER NOT NULL,pending INTEGER NOT NULL,PRIMARY KEY (rid, server, day))").unwrap();
        db.execute("INSERT INTO daily_wins VALUES (7,'ns_300',?,5,0)", [(i64::from(NOW)+28800)/86400]).unwrap();
    }
    let legacy_before = fs::read(source.join("arena_daily_wins.sqlite3")).ok();
    let Fixture { root, source, accounts, settings, authority, actor, peer, native_started } =
        Fixture::bind(root, source, accounts, settings, Purpose::Daily).await;
    let (service, admission, http) = authority.arena315_into_service().await;
    assert_eq!(admission.arena315_options().unwrap().non_consuming(), matches!(case, Case::Zero));
    assert!(!admission.arena315_daily_options().unwrap().non_consuming());
    let account_store = AccountStore::new(accounts);
    let all = account_store.snapshot().unwrap();
    let identity = crate::spending::identity("recruit71", "gjx", 7, "ns_300").unwrap();
    // Recruitment is a real production capability now. Keep this direct-arena
    // fixture focused using the original saved per-role exclusion, without
    // changing producer capabilities or letting the TCP peer simulate recruits.
    let runtime_path=root.path().join("caretaker.protected");
    let mut initial=json!({"schema":1,"enabled":false,"roles":{}});
    initial["roles"][&identity]=json!({"daily_blocked":{"recruit":"Arena-focused saved exclusion"}});
    fs::write(&runtime_path,crate::credentials::protect(&serde_json::to_vec(&json!({"schema":1,"state":initial,"pending":null})).unwrap()).unwrap()).unwrap();
    let runtime = RuntimeStore::new(runtime_path).unwrap();
    let initial = runtime.snapshot().unwrap();
    runtime.set_enabled(initial.revision.as_deref(), true).unwrap();
    let before = runtime.snapshot().unwrap();
    let saved = settings.snapshot().unwrap();
    let plan = before.plan_native315(&all.accounts, &saved.care, i64::from(NOW)).unwrap().unwrap();
    assert_eq!(plan.kind(), "daily");
    // The original saved exclusion leaves Arena and Boss admitted. This direct
    // arena invocation must leave Boss unstarted in the same DAILY owner.
    assert_eq!(plan.daily_native_keys315(&identity).unwrap(), vec!["arena", "guildboss"]);
    let selection = account_store.select_batch(all.revision.as_deref(), &plan.account_ids()).unwrap();
    let reservation = runtime.reserve_selected(before.revision.as_deref(), &plan, &selection).unwrap();
    let execution = runtime.bind_daily190(&reservation, &plan, &admission, &selection).unwrap();
    let guard = selection.guard_for(&all.accounts[0].id).unwrap().unwrap();
    let role = crate::login::gateway::Role { rid:7, server_id:"ns_300".into(), name:"Fixture".into(), level:80 };
    let owner = execution.select(guard, "recruit71", "gjx", &role).unwrap();
    let (_, selected) = selection.into_iter().next().unwrap();
    service.recruit180_connected_selected_fixture(selected).await.unwrap();
    let mut peer = peer.unwrap();
    let mut world = ArenaWorld235::new(1);
    world.free = if matches!(case, Case::NoAttempts|Case::AlreadyDone) { 0 } else { 5 };
    if matches!(case, Case::AlreadyDone) { world.finished = 3; }
    world.full_absence = !matches!(case, Case::Mixed);
    if matches!(case, Case::Mixed) {
        world.tickets = 2;world.ticket_empty_fixture = true;
        world.results = vec![2,2,1,1,1,1,1].into();
    }
    world.refresh_fixture = matches!(case, Case::Refresh);
    let cancel = CancellationToken::new();
    let invocation_began = Instant::now();
    let queued = async {
        let result = service.run_daily_arena315(7, admission.clone(), owner.clone()).await;
        service.disconnect().await;
        result.unwrap()
    };
    let (facts, (), trace) = tokio::join!(queued, actor.unwrap().run(),
        serve235(&mut peer, &mut world, ArenaFault235::None, &cancel, native_started, &source));
    facts.require_daily_owner(&owner).unwrap();
    let summary = facts.summary();
    let diagnostic = format!("elapsed_ms={} done={} wins={} kind={:?} detail={}",
        invocation_began.elapsed().as_millis(),summary.done,summary.evidence[0]["wins"],summary.kind,summary.detail);
    assert!(!facts.pending(),"{diagnostic}");
    assert!(!trace.commands.iter().any(|command| [20207,20209].contains(command)),"{diagnostic}");
    assert_eq!(trace.commands.iter().filter(|command| **command == 20206).count(),
        if matches!(case, Case::Refresh) { 4 } else { 0 },"{diagnostic}");
    let profile = ExecutionGoals235::daily(&original).unwrap().evidence().unwrap();
    assert_eq!(summary.evidence[0]["source"]["executionProfile"], profile);
    assert_eq!(summary.evidence[0]["source"]["source"]["arena"], original);
    let path = source.join("diamond_spending.sqlite3");
    if matches!(case, Case::NoAttempts) {
        assert!(!facts.completed());
        assert_eq!(summary.kind, Kind::Deferred);
        assert_eq!(summary.done, 0);
        assert!(trace.draws.is_empty());
        let db = Connection::open(&path).unwrap();
        assert_eq!(db.query_row::<u32,_,_>(
            "SELECT COUNT(*) FROM sqlite_master WHERE name IN ('entries','arena_controls_v1')", [], |row| row.get(0)).unwrap(), 0);
    } else if matches!(case, Case::AlreadyDone) {
        assert!(facts.completed() && facts.daily_complete());
        assert_eq!(summary.kind, Kind::Completed);
        assert_eq!(summary.done, 0);
        assert!(trace.draws.is_empty());
        assert!(trace.commands.contains(&10400));
        assert!(!trace.commands.iter().any(|c| matches!(c,10500|20201|20203|20206|20207)));
        assert!(states235(&path).is_empty());
    } else {
        assert!(facts.completed() && facts.daily_complete(),"{diagnostic}");
        assert_eq!(summary.kind, Kind::Completed,"{diagnostic}");
        let expected_fights=if matches!(case, Case::Mixed) {7}else{5};
        assert_eq!(summary.done, expected_fights,"{diagnostic}");
        assert_eq!(summary.evidence[0]["wins"], 5,"{diagnostic}");
        assert_eq!(trace.draws.len(), expected_fights,"{diagnostic}");
        let rows = states235(&path);
        assert_eq!(rows.len(), expected_fights,"{diagnostic}");
        let mut confirmed_wins=0;let mut confirmed_losses=0;
        for (_, raw) in rows {
            let row:Value = serde_json::from_str(&raw).unwrap();
            assert_eq!(row["state"], "complete");
            match row["known"]["facts"]["result"].as_u64() {
                Some(1)=>confirmed_wins+=1,Some(2)=>confirmed_losses+=1,_=>panic!("unconfirmed native result"),
            }
            assert_eq!(row["before"]["options"], original);
            assert_eq!(row["before"]["source"]["source"]["arena"], original);
            assert_eq!(row["before"]["source"]["executionProfile"], profile);
            assert_eq!(row["before"]["plan"]["savedOptions"], original);
            assert_eq!(row["before"]["plan"]["executionProfile"], profile);
            assert_eq!(row["known"]["facts"]["plan"]["executionProfile"], profile);
        }
        assert_eq!(confirmed_wins,5);
        assert_eq!(confirmed_losses,if matches!(case, Case::Mixed) {2}else{0});
        assert_eq!(summary.evidence[0]["ticketsUsed"],if matches!(case, Case::Mixed) {2}else{0});
        let journal = crate::economic::Journal::for_role(&path, &identity, 7, "ns_300").unwrap();
        assert_eq!(journal.arena235_wins((i64::from(NOW) + 28800) / 86400).unwrap(), 5);
        if matches!(case, Case::Refresh) {
            let db = Connection::open(&path).unwrap();
            let mut statement = db.prepare("SELECT record_json FROM arena_controls_v1 ORDER BY rowid").unwrap();
            let raw_rows = statement.query_map([], |row| row.get::<_,String>(0)).unwrap()
                .collect::<rusqlite::Result<Vec<_>>>().unwrap();
            assert_eq!(raw_rows.len(), 4);
            for raw in raw_rows {
                let row:Value = serde_json::from_str(&raw).unwrap();
                assert_eq!(row["state"], "complete");
                assert_eq!(row["before"]["options"], original);
                assert_eq!(row["before"]["source"]["executionProfile"], profile);
            }
        }
    }
    owner.report_arena315(&facts).unwrap();
    owner.finish_unstarted315().unwrap();
    let settled = execution.settle(&reservation).unwrap();
    assert!(settled.pending_id.is_none());
    let retries = settled.ledger.value()["roles"][&identity]["daily_retry"].as_array().unwrap();
    assert!(!retries.iter().any(|key| key == "arena"));
    assert!(retries.iter().any(|key| key == "guildboss"),"the unstarted public Boss step must retain its original retry");
    let blocked=&settled.ledger.value()["roles"][&identity]["daily_blocked"];
    if matches!(case, Case::NoAttempts) {
        assert_eq!(blocked["arena"],"Native90005 completion not reached; no automatic replay");
    }else{assert!(blocked.get("arena").is_none());}
    assert_eq!(fs::read(root.path().join("settings.protected")).unwrap(), protected_before);
    assert_eq!(fs::read(source.join("task_params.json")).unwrap(), original_source);
    assert_eq!(fs::read(source.join("arena_daily_wins.sqlite3")).ok(), legacy_before);
    assert_eq!(settings.snapshot().unwrap().revision, revision);
    assert_eq!(http.completed().0, 0);
}

#[test]
fn arena_completion_daily_profile_exact_replay_preserves_manual_zeros_unknown_fields_and_rejects_tampering() {
    let original = manual(Case::Zero);
    let manual = ExecutionGoals235::manual(&original);
    assert_eq!(manual.effective(), &original);
    assert!(manual.evidence().is_none());
    assert_eq!(ExecutionGoals235::replay(&original, None).unwrap().effective(), &original);
    let daily = ExecutionGoals235::daily(&original).unwrap();
    let evidence = daily.evidence().unwrap();
    assert_eq!(daily.effective()["times"], 0);
    assert_eq!(daily.effective()["target_wins"], 5);
    assert_eq!(daily.effective()["max_fights"], 10);
    assert_eq!(daily.effective()["max_buy"], 0);
    assert_eq!(daily.effective()["daily_only"], false);
    assert_eq!(daily.effective()["daily_five"], true);
    assert_eq!(daily.effective()["is_auto"], original["is_auto"]);
    assert_eq!(daily.effective()["pick"], original["pick"]);
    assert_eq!(daily.effective()["future"], original["future"]);
    assert_eq!(ExecutionGoals235::replay(&original, Some(&evidence)).unwrap().effective(), daily.effective());
    for field in ["schema", "kind", "originalOptions", "effectiveOptions", "grantsReplay", "extra"] {
        let mut changed = evidence.clone();
        changed[field] = json!("changed");
        assert!(ExecutionGoals235::replay(&original, Some(&changed)).is_err(), "{field}");
    }
    assert!(daily.require_binding(&original, false).is_err());
    assert!(manual.require_binding(&original, true).is_err());
    let mut other = original.clone();
    other["pick"] = json!("highest");
    assert!(daily.require_binding(&other, true).is_err());
    assert!(ExecutionGoals235::replay(&other, Some(&evidence)).is_err());
}

#[path="daily_v8_native_tests.rs"]
mod complete_v8;

#[path="daily_v8_friend_tests.rs"]
mod complete_v8_friend;

#[path="daily_v8_equipment_native_tests.rs"]
mod complete_v8_equipment;

#[path="daily_v8_battlepass_native_tests.rs"]
mod complete_v8_battlepass;
