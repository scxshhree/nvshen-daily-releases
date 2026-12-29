//! Real finalizer and DAILY producer from saved imported or local settings.
use super::*;

async fn review_daily_case(fault:Fault,cancel_before_actor:bool,point:Option<&'static str>,unknown:bool){
    use crate::care::runtime_store::Store as RuntimeStore;
    let Fixture{root,source,accounts,settings,authority,actor,peer,native_started}=revision_daily_fixture(false).await;
    let(service,admission,_http)=authority.arena315_into_service().await;
    let account_store=AccountStore::new(accounts);let all=account_store.snapshot().unwrap();
    let identity=crate::spending::identity("recruit71","gjx",7,"ns_300").unwrap();
    let day=chrono::DateTime::from_timestamp(i64::from(NOW),0).unwrap().with_timezone(&chrono::FixedOffset::east_opt(28800).unwrap()).format("%Y-%m-%d").to_string();
    let mut ledger=json!({"schema":1,"enabled":true,"roles":{}});
    ledger["roles"][&identity]=json!({"daily_day":day,"daily_state":"done","daily_next_at":NOW-1,"daily_retry":["actclaim"],"daily_attempts":1,"daily_attempt_day":day,"daily_blocked":{}});
    let runtime_path=root.path().join("caretaker.protected");
    fs::write(&runtime_path,crate::credentials::protect(&serde_json::to_vec(&json!({"schema":1,"state":ledger,"pending":null})).unwrap()).unwrap()).unwrap();
    let runtime=RuntimeStore::new(runtime_path).unwrap();let before=runtime.snapshot().unwrap();let saved=settings.snapshot().unwrap();
    let original=admission.daily_complete_original().unwrap();
    let plan=before.ledger.plan_native_complete_v8(&all.accounts,&saved.care,i64::from(NOW),&original).unwrap().unwrap();
    assert_eq!(plan.daily_native_keys315(&identity).unwrap(),vec!["actclaim"]);
    let selection=account_store.select_batch(all.revision.as_deref(),&plan.account_ids()).unwrap();
    let reservation=runtime.reserve_selected(before.revision.as_deref(),&plan,&selection).unwrap();
    let execution=runtime.bind_daily190(&reservation,&plan,&admission,&selection).unwrap();
    let guard=selection.guard_for(&all.accounts[0].id).unwrap().unwrap();
    let role=crate::login::gateway::Role{rid:7,server_id:"ns_300".into(),name:"Fixture".into(),level:80};
    let owner=execution.select(guard,"recruit71","gjx",&role).unwrap();
    let(_,selected)=selection.into_iter().next().unwrap();service.recruit180_connected_selected_fixture(selected).await.unwrap();
    if let Some(point)=point {crate::transport::pyramid_native::set_test_hook(point,Box::new(|cancel|cancel.cancel()));}
    let mut peer=peer.unwrap();let mut world=World::new(7);world.wallet["activity"]=json!(135);
    let queued=async{let run=service.pyramid_review_run_daily(&admission,owner.clone(),cancel_before_actor).await.unwrap();service.disconnect().await;run};
    let(run,(),trace)=tokio::join!(queued,actor.unwrap().run(),peer_loop(&mut peer,&mut world,fault,native_started));
    assert_eq!(run.summary.done,0);assert!(trace.commands.contains(&10400));assert!(trace.commands.contains(&20300));
    if unknown {
        assert!(run.facts.is_none());assert_eq!(run.summary.kind,Kind::Pending);
        assert_eq!(trace.writes.len(),1);run.step.read_original(run.step.nonce()).unwrap();
        assert!(execution.settle(&reservation).is_err());
        assert_eq!(runtime.snapshot().unwrap().pending_id.as_deref(),Some(reservation.id()));
        assert_ne!(records(&source.join("diamond_spending.sqlite3"))[0]["state"],"not_sent");
    }else{
        assert!(trace.writes.is_empty());assert!(!trace.commands.contains(&30112));
        let facts=std::sync::Arc::new(run.facts.expect("actual before-wire failure must return its private DAILY fact"));
        assert_eq!(facts.outcome(),crate::daily_complete::StepDisposition::ReadFailed);assert!(!facts.pending());
        assert!(facts.require_step(&run.foreign).is_err());facts.require_step(&run.step).unwrap();
        run.step.report_pyramid(facts.clone()).unwrap();
        assert!(run.step.report_pyramid(facts.clone()).is_err());
        assert!(run.foreign.report_pyramid(facts.clone()).is_err());
        assert!(run.step.read_current(run.step.nonce()).is_err());facts.recheck_original().unwrap();
        let report=owner.complete_step_reported_v8("actclaim").unwrap().unwrap();
        assert_eq!(report.disposition(),crate::daily_complete::StepDisposition::ReadFailed);assert_eq!(report.remaining(),1);

        let settled=execution.settle(&reservation).unwrap();assert!(settled.pending_id.is_none());
        assert!(settled.ledger.value()["roles"][&identity]["daily_retry"].as_array().unwrap().contains(&json!("actclaim")));
        let rows=records(&source.join("diamond_spending.sqlite3"));
        if point==Some("wire-sql") {assert_eq!(rows.len(),1);assert_eq!(rows[0]["state"],"not_sent");}
        else{assert!(rows.is_empty());}
    }
}

#[tokio::test]
async fn pyramid_revision_real_daily_before_actor_failure_reports_same_step_once(){review_daily_case(Fault::None,true,None,false).await;}
#[tokio::test]
async fn pyramid_revision_real_daily_partial_read_failure_reports_same_step_once(){review_daily_case(Fault::Partial,false,None,false).await;}
#[tokio::test]
async fn pyramid_revision_real_daily_owner_before_reserve_failure_reports_same_step_once(){review_daily_case(Fault::None,false,Some("before-journal-create"),false).await;}
#[tokio::test]
async fn pyramid_revision_real_daily_durable_not_sent_reports_same_step_once(){review_daily_case(Fault::None,false,Some("wire-sql"),false).await;}
#[tokio::test]
async fn pyramid_revision_real_daily_unknown_ack_retains_started_and_original_reservation(){review_daily_case(Fault::MissingAck,false,None,true).await;}

#[tokio::test]
async fn manual_daily_local_workspace_pyramid_confirms_only_first_free_draw() {
    Box::pin(manual_workspace_case(Fault::None)).await;
}

#[tokio::test]
async fn manual_daily_local_workspace_pyramid_keeps_unknown_for_alias_next_day() {
    Box::pin(manual_workspace_case(Fault::MissingAck)).await;
}

async fn manual_workspace_case(fault: Fault) {
    let root = tempfile::tempdir().unwrap();
    let settings_path = root.path().join("settings.protected");
    let settings = Store::new(settings_path.clone());
    let source = root.path().join("legacy");
    let saved = settings.create_local_workspace(None).unwrap();
    settings.inject_external_change_for_test(saved.revision.as_deref(), |document| {
        document["params"]["actchain"] = json!({
            "retry_keys": ["actclaim"], "claim_passes": false, "claim_festival": false
        });
    }).unwrap();
    let protected_before = fs::read(&settings_path).unwrap();
    let accounts_path = root.path().join("accounts.protected");
    let accounts = AccountStore::new(accounts_path.clone());
    let mut revision = None;
    for account in ["recruit71", "recruit71-alias"] {
        let mut row = NewAccount::temporary(account.into(), "synthetic-password".into(), Channel::Gjx);
        row.binding = Some(Binding {rid: 7, server_id: "ns_300".into(), name: "Fixture".into()});
        revision = accounts.add(revision.as_deref(), row).unwrap().revision;
    }
    let accounts_before = fs::read(&accounts_path).unwrap();
    let (batch, trace) = manual_workspace_run(root.path(), &settings, &accounts, "recruit71", NOW, fault).await;
    assert_eq!(trace.writes, vec![json!({})]);
    let finalizer = trace.commands.iter().position(|&cmd| cmd == 20300).unwrap();
    let draw = trace.commands.iter().position(|&cmd| cmd == 30112).unwrap();
    assert!(finalizer < draw);
    let pending = fault == Fault::MissingAck;
    let row = batch.results.iter().find(|row| row.task == "actclaim").unwrap();
    assert_eq!(row.kind, if pending {Kind::Pending} else {Kind::Completed}, "{batch:?}");
    assert_eq!(row.done, usize::from(!pending));
    assert_eq!(batch.remaining, if pending {vec!["actclaim".to_owned()]} else {vec![]});
    let history = crate::history::Store::new(&root.path().join("run-history-v1.sqlite3"));
    let row = history.get(batch.history_id.as_deref().unwrap()).unwrap().unwrap();
    use crate::login::service::ManualDailyPhase::{Completed, Pending, Started};
    assert_eq!(row.steps.iter().map(|step|(step.task.as_str(),step.phase)).collect::<Vec<_>>(),
        vec![("actdaily", Started), ("actdaily", Completed), ("actclaim", Started),
            ("actclaim", if pending {Pending} else {Completed})]);
    assert_eq!(row.verification.iter().any(|entry|entry.task == "actclaim" && entry.write_result_unknown), pending);
    let path = source.join("diamond_spending.sqlite3");
    let original = records(&path);
    assert_eq!(original.len(), 1);
    assert_eq!(original[0]["before"]["daily"], true);
    assert_eq!(original[0]["state"], if pending {"wire_entered"} else {"complete"});
    let receipt = receipt_path(&source, 7);
    let receipt_raw = fs::read(&receipt).unwrap();
    let data: Value = serde_json::from_slice(&receipt_raw).unwrap();
    assert_eq!(!data["pending"].is_null(), pending);
    if pending {
        let (later, trace) = manual_workspace_run(
            root.path(), &settings, &accounts, "recruit71-alias", NOW + 86_400, Fault::None,
        ).await;
        let row = later.results.iter().find(|row| row.task == "actclaim").unwrap();
        assert!(matches!(row.kind, Kind::Pending | Kind::Deferred), "{later:?}");
        assert!(later.remaining.contains(&"actclaim".to_owned()));
        assert!(!trace.commands.contains(&30112));
        assert_eq!(records(&path), original);
        assert_eq!(fs::read(&receipt).unwrap(), receipt_raw);
    } else {
        assert_eq!(data["completed"]["slot"], 6);
    }
    assert_eq!(Connection::open(&path).unwrap()
        .query_row::<u32,_,_>("SELECT COUNT(*) FROM entries", [], |row| row.get(0)).unwrap(), 0);
    assert_eq!(fs::read(&settings_path).unwrap(), protected_before);
    assert_eq!(fs::read(&accounts_path).unwrap(), accounts_before);
    assert_eq!(fs::read(source.join("unattended.lock")).unwrap(), b"");
    for name in ["task_params.json", "unattended_settings.json", "unattended.json"] {
        assert!(!source.join(name).exists());
    }
    assert!(!root.path().join("caretaker.protected").exists());
}

#[inline(never)]
fn manual_workspace_run<'a>(
    root: &'a Path, settings: &'a Store, accounts: &'a AccountStore, account: &'a str,
    epoch: u32, fault: Fault,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = (crate::tasks::Batch, Trace)> + 'a>> {
    Box::pin(async move {
        let saved = settings.snapshot().unwrap();
        let execution = ExecutionAdmission::load(settings, saved.revision.as_deref(),
            &root.join("free-rewards-v1.sqlite3")).unwrap();
        assert!(execution.pyramid_original().is_err());
        let saved = accounts.snapshot().unwrap();
        let id = &saved.accounts.iter().find(|row|row.account == account).unwrap().id;
        let selection = accounts.select_batch(saved.revision.as_deref(), std::slice::from_ref(id)).unwrap();
        let guard = selection.guard_for(id).unwrap().unwrap();
        let (session, mut actor, mut peer, scope, _) =
            crate::transport::close_diagnostic_tests::seeded_actor274(7, epoch).await;
        let started = actor.native_clock.as_ref().unwrap().sampled_at_for_test();
        let clock = actor.native_clock.as_ref().unwrap().observation(session.scope_nonce()).unwrap();
        let role = crate::login::gateway::Role {
            rid: 7, server_id: "ns_300".into(), name: "Fixture".into(), level: 80,
        };
        let (service, execution, http) = Authority::selected_account274(
            &root.join("leases"), session, scope, clock, Constraints::role_day(),
            execution, guard, Purpose::Manual, role, account,
        ).await.arena315_into_service().await;
        http.repeat_first_pending_for_fixture(2);
        service.recruit180_connected_selected_fixture(selection.into_iter().next().unwrap().1).await.unwrap();
        let mut world = World::new(7);
        world.now = epoch;
        world.end = epoch + 7200;
        world.wallet["activity"] = json!(135);
        peer.write_all(&frame(10302, world.wallet.clone())).await.unwrap();
        let input = actor.stonedun_reads.input_counter();
        let assets = stonedun_native_read::read_observed_packet(
            &mut actor.stream, &mut actor.buffer, &actor.codec, &mut actor.sequence, &input,
        ).await.unwrap();
        assert_eq!(assets.command, 10302);
        actor.remember(assets).unwrap();
        actor.heartbeat_interval = Duration::from_secs(600);
        let run = async {
            let result = service.run_manual_daily(7, 7, "ns_300".into(), execution, false).await;
            service.disconnect().await;
            result
        };
        let (batch, (), trace) = tokio::join!(
            Box::pin(run), Box::pin(actor.run()), Box::pin(peer_loop(&mut peer, &mut world, fault, started)),
        );
        (batch.unwrap(), trace)
    })
}
