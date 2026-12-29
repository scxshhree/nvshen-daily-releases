//! Real saved account/V8 reservation/Step/Actor/13311+13334/canonical receipts.
//! Focused cases leave the rest of DAILY unstarted.
use super::*;
use crate::care::runtime_store::Store as RuntimeStore;

#[path = "manual_daily_default_native_tests.rs"]
mod default_chain;

#[derive(Clone,Copy)]
enum FriendCase{Eleven,Ten,Disabled,Unknown}
#[tokio::test]
async fn daily_v8_friend_actual_eleven_requests_confirms_original_ten_cap_and_retains_one_private_deferred(){friend_case(FriendCase::Eleven).await;}
#[tokio::test]
async fn daily_v8_friend_actual_ten_requests_reaches_private_zero_only_after_both_native_lists_confirm(){friend_case(FriendCase::Ten).await;}
#[tokio::test]
async fn daily_v8_friend_original_agree_false_onekey_false_reads_roster_without_agree_or_receipt(){friend_case(FriendCase::Disabled).await;}
#[tokio::test]
async fn daily_v8_friend_actual_ack_cancellation_keeps_original_attempted_receipt_started_and_reservation(){friend_case(FriendCase::Unknown).await;}
#[tokio::test]
async fn manual_daily133_connected_run_owns_free_point_gold_and_finalizer_without_caretaker_writes(){
    for unknown in [false,true]{
        Box::pin(manual_gold_run(unknown, false, SettingsSource::Imported)).await;
    }
}

#[tokio::test]
async fn manual_daily134_connected_run_reports_saved_exclusion_without_sending_it(){
    Box::pin(manual_gold_run(false, true, SettingsSource::Imported)).await;
}

#[tokio::test]
async fn manual_daily_local_workspace_runs_saved_gold_and_keeps_unknown_receipts() {
    for unknown in [false, true] {
        Box::pin(manual_gold_run(unknown, false, SettingsSource::Local)).await;
    }
}

#[derive(Clone, Copy)]
enum SettingsSource {
    Imported,
    Local,
}

fn save_manual_gold_settings(
    root: &std::path::Path,
    source_kind: SettingsSource,
    exclude_mail: bool,
) -> (PathBuf, Store, crate::settings::Snapshot, Option<Vec<u8>>) {
    let settings = Store::new(root.join("settings.protected"));
    let source = root.join("legacy");
    let controls = json!({
        "retry_keys": if exclude_mail { vec!["mail", "goldtouch"] } else { vec!["goldtouch"] },
        "excluded_keys": if exclude_mail { vec!["mail"] } else { vec![] },
        "claim_passes": false,
        "claim_festival": false
    });
    match source_kind {
        SettingsSource::Imported => {
            fs::create_dir(&source).unwrap();
            fs::write(source.join("unattended.lock"), b"").unwrap();
            let bytes = serde_json::to_vec(&json!({
                "goldtouch": {"do_base": true, "do_adv": true, "dry_run": false},
                "actchain": controls
            })).unwrap();
            fs::write(source.join("task_params.json"), &bytes).unwrap();
            let saved = settings.import_folder(None, &source).unwrap();
            (source, settings, saved, Some(bytes))
        }
        SettingsSource::Local => {
            let saved = settings.create_local_workspace(None).unwrap();
            let saved = settings.save_task(
                saved.revision.as_deref(), "goldtouch", json!({"do_base": true, "dry_run": false}),
            ).unwrap();
            // Restrict this loopback to the gold and finalizer steps using the preserved profile.
            settings.inject_external_change_for_test(saved.revision.as_deref(), |document| {
                document["params"]["actchain"] = controls;
            }).unwrap();
            let saved = settings.snapshot().unwrap();
            (source, settings, saved, None)
        }
    }
}

fn assert_manual_gold_workspace(source: &std::path::Path, config: Option<&[u8]>) {
    assert_eq!(fs::read(source.join("unattended.lock")).unwrap(), b"");
    let task_params = source.join("task_params.json");
    if let Some(config) = config {
        assert_eq!(fs::read(task_params).unwrap(), config);
    } else {
        assert!(!task_params.exists());
        assert!(!source.join("unattended_settings.json").exists());
    }
    assert!(!source.join("unattended.json").exists());
}

async fn manual_gold_run(unknown: bool, exclude_mail: bool, source_kind: SettingsSource) {
    let root=tempfile::tempdir().unwrap();
    let (source, settings, _, settings_bytes) =
        save_manual_gold_settings(root.path(), source_kind, exclude_mail);
    let settings_path=root.path().join("settings.protected");
    let protected_before=fs::read(&settings_path).unwrap();
    let accounts=root.path().join("accounts.protected");
    let account_store=AccountStore::new(accounts.clone());
    let mut account=NewAccount::temporary("recruit71".into(),"synthetic-password".into(),Channel::Gjx);
    let binding=Binding{rid:7,server_id:"ns_300".into(),name:"Fixture".into()};
    account.binding=Some(binding.clone());
    let mut saved=account_store.add(None,account).unwrap();
    let first=saved.accounts[0].id.clone();
    let alias = if unknown && matches!(source_kind, SettingsSource::Local) {
        let mut account=NewAccount::temporary("recruit71-alias".into(),"synthetic-password".into(),Channel::Gjx);
        account.binding=Some(binding);
        saved=account_store.add(saved.revision.as_deref(),account).unwrap();
        Some(saved.accounts.iter().find(|row| row.account=="recruit71-alias").unwrap().id.clone())
    } else { None };
    let accounts_before=fs::read(&accounts).unwrap();
    let selection=account_store.select_batch(saved.revision.as_deref(),&[first]).unwrap();
    let Fixture{root,source,authority,actor,peer,native_started,..}=Fixture::bind(root,source,accounts.clone(),settings,Purpose::Daily).await;
    let(service,admission,http)=authority.arena315_into_service().await;
    http.repeat_first_pending_for_fixture(2);
    service.recruit180_connected_selected_fixture(selection.into_iter().next().unwrap().1).await.unwrap();
    let before=service.operation_revision();service.cancel();
    let rejected=service.run_manual_daily_after_preparation(7,7,"ns_300".into(),admission.clone(),false,Some(before)).await;
    assert!(rejected.is_err());
    let mut actor=actor.unwrap();
    let mut peer=peer.unwrap();
    seed_manual_gold_assets(&mut actor,&mut peer).await;
    let receipt=admission.reward_admission().journal_path.clone();
    let run=async{
        let result=service.run_manual_daily(7,7,"ns_300".into(),admission,false).await;
        service.disconnect().await;
        result
    };
    let (batch,(),commands)=tokio::join!(
        Box::pin(run), Box::pin(actor.run()), Box::pin(manual_gold_peer(peer,native_started,NOW,unknown,None,None)),
    );
    let batch=batch.unwrap();
    assert_eq!(commands.iter().filter(|command|**command==23607).count(),1);
    assert!(batch.history_id.is_some(),"{:?}",batch.history_error);
    let history=crate::history::Store::new(&receipt.with_file_name("run-history-v1.sqlite3"));
    let record=history.get(batch.history_id.as_deref().unwrap()).unwrap().unwrap();
    use crate::login::service::ManualDailyPhase::{Completed, Pending, Skipped, Started};
    let phases=record.steps.iter().map(|step|(step.task.as_str(),step.phase)).collect::<Vec<_>>();
    if unknown {
        assert_eq!(phases,vec![("goldtouch",Started),("goldtouch",Pending)]);
    } else {
        let mut expected=vec![("goldtouch",Started),("goldtouch",Completed),
            ("actdaily",Started),("actdaily",Completed)];
        if exclude_mail {expected.insert(0,("mail",Skipped));}
        assert_eq!(phases,expected);
    }
    let gold=batch.results.iter().find(|row|row.task=="goldtouch").unwrap();
    if unknown{
        assert_eq!(gold.kind,crate::free_rewards::Kind::Pending);
        assert!(batch.remaining.contains(&"goldtouch".into()));
        assert!(!commands.contains(&20300));
    }else{
        assert_eq!(gold.done,1);
        if exclude_mail{
            assert_eq!(batch.remaining,vec!["mail".to_owned()]);
            assert!(batch.stop_reason.is_some());
            let mail=batch.results.iter().find(|row|row.task=="mail").unwrap();
            assert_eq!(mail.kind,crate::free_rewards::Kind::Skipped);
            assert_eq!(mail.done,0);
            assert_eq!(mail.remaining_rewards,0);
        }else{
            assert!(batch.remaining.is_empty(),"{:?}: {:?}; {:?}",
                batch.remaining,batch.results.iter().map(|row|&row.detail).collect::<Vec<_>>(),commands);
        }
        assert!(batch.results.iter().any(|row|row.task=="actdaily"));
        assert!(commands.contains(&20300));
    }
    let db=Connection::open_with_flags(&receipt,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let state:String=db.query_row("SELECT state FROM free_reward_receipts WHERE task='goldtouch'",[],|row|row.get(0)).unwrap();
    assert_eq!(state,if unknown{"attempted"}else{"confirmed"});
    drop(db);
    drop(service);
    if let Some(alias) = alias {
        Box::pin(assert_manual_gold_alias_next_day(root.path(), &receipt, alias)).await;
    }
    for file in ["caretaker.protected","caretaker-events.sqlite3","caretaker-journal.protected"]{
        assert!(!root.path().join(file).exists());
    }
    assert_eq!(fs::read(&settings_path).unwrap(),protected_before);
    assert_manual_gold_workspace(&source, settings_bytes.as_deref());
    assert_eq!(fs::read(&accounts).unwrap(),accounts_before);
}

async fn assert_manual_gold_alias_next_day(root: &std::path::Path, receipt: &std::path::Path, alias: String) {
    let before = fs::read(receipt).unwrap();
    let settings = Store::new(root.join("settings.protected"));
    let admission = ExecutionAdmission::load(
        &settings, settings.snapshot().unwrap().revision.as_deref(), receipt,
    ).unwrap();
    let accounts = AccountStore::new(root.join("accounts.protected"));
    let selection = accounts.select_batch(
        accounts.snapshot().unwrap().revision.as_deref(), std::slice::from_ref(&alias),
    ).unwrap();
    let guard = selection.guard_for(&alias).unwrap().unwrap();
    let now = NOW + 86400;
    let (session, mut actor, mut peer, scope, _) =
        crate::transport::close_diagnostic_tests::seeded_actor274(7, now).await;
    actor.heartbeat_interval = Duration::from_secs(600);
    let clock = actor.native_clock.as_ref().unwrap();
    let started = clock.sampled_at_for_test();
    let clock = clock.observation(session.scope_nonce()).unwrap();
    let role = crate::login::gateway::Role{rid:7,server_id:"ns_300".into(),name:"Fixture".into(),level:80};
    let authority = Authority::selected_account274(
        &root.join("leases"), session, scope, clock, Constraints::role_day(), admission,
        guard, Purpose::Daily, role, "recruit71-alias",
    ).await;
    let (service, admission, http) = authority.arena315_into_service().await;
    http.repeat_first_pending_for_fixture(2);
    seed_manual_gold_assets(&mut actor, &mut peer).await;
    let run = async {
        let result = service.run_manual_daily(7, 7, "ns_300".into(), admission, false).await;
        service.disconnect().await;
        result
    };
    let (result, (), commands) = tokio::join!(
        Box::pin(run), Box::pin(actor.run()), Box::pin(manual_gold_peer(peer, started, now, false, None, None)),
    );
    let batch = result.unwrap();
    assert_eq!(batch.results[0].task, "goldtouch");
    assert_eq!(batch.results[0].kind, crate::free_rewards::Kind::Pending);
    assert_eq!(batch.results[0].done, 0);
    assert!(batch.remaining.contains(&"goldtouch".into()));
    assert!(!commands.iter().any(|cmd| [23606, 23607, 20300].contains(cmd)));
    assert_eq!(fs::read(receipt).unwrap(), before);
}

async fn seed_manual_gold_assets(actor:&mut Actor,peer:&mut TcpStream) {
    peer.write_all(&frame(10302,json!({"lev":80,"activity":120,"gold":5000,"red_gold":200,"coin":90000}))).await.unwrap();
    let input=actor.stonedun_reads.input_counter();
    let assets=stonedun_native_read::read_observed_packet(&mut actor.stream,&mut actor.buffer,&actor.codec,&mut actor.sequence,&input).await.unwrap();
    assert_eq!(assets.command,10302);
    actor.remember(assets).unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn manual_daily134_batch_keeps_native_unknown_and_confirmed_roles_separate() {
    Box::pin(manual_daily_batch_two_roles(false, SettingsSource::Imported)).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn manual_daily_local_workspace_batch_keeps_pending_and_confirmed_roles_separate() {
    Box::pin(manual_daily_batch_two_roles(false, SettingsSource::Local)).await;
}

#[test]
fn manual_daily_local_workspace_batch_keeps_original_lock_before_preparing_journals() {
    let root = tempfile::tempdir().unwrap();
    let (source, settings, saved, _) = save_manual_gold_settings(root.path(), SettingsSource::Local, false);
    let receipt = root.path().join("free-rewards-v1.sqlite3");
    let economic = source.join("diamond_spending.sqlite3");
    let admission = ExecutionAdmission::load(&settings, saved.revision.as_deref(), &receipt).unwrap();
    let lock = source.join("unattended.lock");
    let owner = fs::OpenOptions::new().read(true).write(true).open(&lock).unwrap();
    fs2::FileExt::try_lock_exclusive(&owner).unwrap();
    assert!(admission.clone().prepare_manual_daily_batch().is_err());
    assert!(!receipt.exists() && !economic.exists());
    drop(owner);

    let parked = source.join("unattended-test-original.lock");
    fs::rename(&lock, &parked).unwrap();
    fs::write(&lock, b"").unwrap();
    assert!(admission.prepare_manual_daily_batch().is_err());
    assert!(!receipt.exists() && !economic.exists());
    assert_eq!(fs::read(parked).unwrap(), b"");
    assert_manual_gold_workspace(&source, None);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn selected_tasks142_batch_keeps_native_unknown_and_confirmed_roles_separate() {
    Box::pin(manual_daily_batch_two_roles(true, SettingsSource::Imported)).await;
}

async fn manual_daily_batch_two_roles(selected: bool, source_kind: SettingsSource) {
    use crate::batch::{Controller,Mode,Status};
    use crate::login::service::ManualDailyPhase::{Completed, Pending, Started};
    let root=tempfile::tempdir().unwrap();
    let (source, settings, saved_settings, settings_bytes) =
        save_manual_gold_settings(root.path(), source_kind, false);
    let settings_path=root.path().join("settings.protected");
    let protected_before=fs::read(&settings_path).unwrap();
    let accounts_path=root.path().join("accounts.protected");
    let account_store=AccountStore::new(accounts_path.clone());
    let roles=[("unconfirmed",7,"Fixture"),("confirmed",9,"Fixture")];
    let mut saved=account_store.snapshot().unwrap();
    let mut ids=vec![];
    for (account,rid,name) in roles {
        let mut row=NewAccount::temporary(account.into(),"synthetic-password".into(),Channel::Gjx);
        row.binding=Some(Binding{rid,server_id:"ns_300".into(),name:name.into()});
        saved=account_store.add(saved.revision.as_deref(),row).unwrap();
        ids.push(saved.accounts.iter().find(|item|item.account==account).unwrap().id.clone());
    }
    let accounts_before=fs::read(&accounts_path).unwrap();
    let selection=account_store.select_batch(saved.revision.as_deref(),&ids).unwrap();
    let receipt_path=root.path().join("free-rewards-v1.sqlite3");
    let events=std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let output=events.clone();
    let admission=ExecutionAdmission::load(&settings,saved_settings.revision.as_deref(),&receipt_path)
        .unwrap().observe_manual_daily(move|step|output.lock().unwrap().push(step));
    let mut connections=vec![];
    for ((account,rid,name),id) in roles.into_iter().zip(&ids) {
        let guard=selection.guard_for(id).unwrap().unwrap();
        let (session,mut actor,mut peer,scope,_)=crate::transport::close_diagnostic_tests::seeded_actor274(rid,NOW).await;
        actor.heartbeat_interval=Duration::from_secs(600);
        let started=actor.native_clock.as_ref().unwrap().sampled_at_for_test();
        let clock=actor.native_clock.as_ref().unwrap().observation(session.scope_nonce()).unwrap();
        let role=crate::login::gateway::Role{rid,server_id:"ns_300".into(),name:name.into(),level:80};
        let authority=Authority::selected_account274(&root.path().join("leases"),session,scope,clock,
            Constraints::role_day(),admission.clone(),guard,Purpose::Daily,role,account).await;
        let (service,_,http)=authority.arena315_into_service().await;
        http.repeat_first_pending_for_fixture(2);
        seed_manual_gold_assets(&mut actor,&mut peer).await;
        connections.push((service, Box::pin(actor.run()), peer, started));
    }
    let [(first,first_actor,first_peer,first_started),(second,second_actor,second_peer,second_started)]:
        [_;2]=connections.try_into().ok().unwrap();
    let controller=Controller::daily190_connected_timer_fixture(vec![first,second]);
    assert!(controller.start_manual_daily(
        account_store.select_batch(saved.revision.as_deref(),&ids).unwrap(),admission.clone(),false,13,
    ).is_err());
    let economic_path=source.join("diamond_spending.sqlite3");
    assert!(!receipt_path.exists());
    assert!(!economic_path.exists());
    let mode=if selected{Mode::Tasks}else{Mode::ManualDaily};
    let run_id=if selected{
        controller.start(crate::batch::Request{accounts:selection,admission,mode,concurrency:2,
            keys:vec!["goldtouch".into()]}).unwrap()
    }else{
        controller.start_manual_daily(selection,admission,false,2).unwrap()
    };
    assert!(receipt_path.is_file());
    assert!(economic_path.is_file());
    let (at_write,observe_write)=tokio::sync::oneshot::channel();
    let (resume_write,wait_resume)=tokio::sync::oneshot::channel();
    let first_wire = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let second_wire = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let monitor=async {
        let started=Instant::now();
        // The fixture stalls the ACK until it observes the live row. Bound
        // this checkpoint and terminal publication independently.
        let result=match tokio::time::timeout(Duration::from_secs(30),observe_write).await {
            Ok(Ok(()))=>{
                let reached=started.elapsed();
                let terminal_started=Instant::now();
                tokio::time::timeout(Duration::from_secs(30),async {
                    let live=controller.snapshot().await;
                    assert!(live.active);
                    assert_eq!(live.run_id.as_deref(),Some(run_id.as_str()));
                    let row=&live.rows[1];
                    assert_eq!((row.role.rid,row.status),(9,Status::Running));
                    if !selected { assert_eq!(row.remaining, ["goldtouch", "actdaily"]); }
                    assert_eq!(row.steps.iter().map(|step|(step.task.as_str(),step.phase)).collect::<Vec<_>>(),
                        [("goldtouch",Started)]);
                    assert!(row.history_id.is_none()&&row.results.is_empty());
                    resume_write.send(()).unwrap();
                    while controller.snapshot().await.active {
                        tokio::time::sleep(Duration::from_millis(10)).await;
                    }
                    eprintln!("[daily-batch-terminal] write_ms={} terminal_ms={}",
                        reached.as_millis(), terminal_started.elapsed().as_millis());
                }).await.map_err(|_|"terminal publication timed out after second role sent")
            }
            Ok(Err(_))=>Err("second role closed before sending"),
            Err(_)=>Err("second role timed out before sending"),
        };
        if let Err(reason)=result {
            let snapshot = tokio::time::timeout(Duration::from_secs(2), controller.snapshot()).await
                .ok().map(|snapshot| snapshot.rows.into_iter()
                    .map(|row| (row.role.rid, row.status, row.detail, row.steps)).collect::<Vec<_>>());
            panic!(
                "Batch supervision failed: {reason}; rows={snapshot:?}; role 7 wire={:?}; role 9 wire={:?}",
                first_wire.lock().unwrap(), second_wire.lock().unwrap(),
            );
        }
    };
    // The loopback peers and both socket owners progress independently of batch storage work.
    let first_actor = tokio::spawn(first_actor);
    let second_actor = tokio::spawn(second_actor);
    let first_peer = {
        let wire = first_wire.clone();
        tokio::spawn(async move {
            manual_gold_peer(first_peer, first_started, NOW, true, None, Some(&wire)).await
        })
    };
    let second_peer = {
        let wire = second_wire.clone();
        tokio::spawn(async move {
            manual_gold_peer(second_peer, second_started, NOW, false, Some((at_write, wait_resume)), Some(&wire)).await
        })
    };
    let ((), first_actor, second_actor, first_commands, second_commands) =
        tokio::join!(Box::pin(monitor), first_actor, second_actor, first_peer, second_peer);
    first_actor.unwrap();
    second_actor.unwrap();
    let first_commands = first_commands.unwrap();
    let second_commands = second_commands.unwrap();
    let snapshot=controller.snapshot().await;
    assert_eq!(snapshot.run_id.as_deref(),Some(run_id.as_str()));
    assert_eq!(snapshot.mode,Some(mode));
    assert_eq!(snapshot.concurrency,2);
    assert!(!snapshot.holds_sessions);
    assert!(!snapshot.caretaker_settled);
    assert_eq!(snapshot.rows.len(),2);
    for (index,row) in snapshot.rows.iter().enumerate() {
        assert_eq!(row.status,if index==0{Status::Pending}else{Status::Completed},
            "{}: {}; {:?}; commands: {:?}; {:?}",row.account,row.detail,row.results,first_commands,second_commands);
    }
    let history=crate::history::Store::new(&root.path().join("run-history-v1.sqlite3"));
    let db=Connection::open_with_flags(&receipt_path,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    assert_eq!(db.query_row("SELECT COUNT(*) FROM free_reward_receipts WHERE task='goldtouch'",[],
        |row|row.get::<_,u32>(0)).unwrap(),2);
    let events=events.lock().unwrap();
    for (index,(account,rid,name)) in roles.into_iter().enumerate() {
        let unknown=index==0;
        let row=&snapshot.rows[index];
        assert_eq!(row.account,account);
        assert_eq!((row.role.rid,row.role.name.as_str()),(rid,name));
        assert!(!row.connected);
        assert_eq!(row.results[0].task,"goldtouch");
        let kind=if !unknown{crate::free_rewards::Kind::Completed}else if selected{
            crate::free_rewards::Kind::Failed
        }else{crate::free_rewards::Kind::Pending};
        assert_eq!(row.results[0].kind,kind);
        assert_eq!(row.remaining.contains(&"goldtouch".into()),unknown&&!selected);
        assert!(row.history_error.is_none(),"{:?}",row.history_error);
        let record=history.get(row.history_id.as_deref().unwrap()).unwrap().unwrap();
        assert_eq!(record.step_source,selected.then_some(crate::history::StepSource::SelectedTasks));
        assert_eq!((record.role.rid,record.role.name.as_str()),(rid,name));
        assert_eq!(record.remaining,row.remaining);
        assert_eq!(record.results[0].kind,row.results[0].kind);
        let saved=record.steps.iter().map(|step|(step.task.as_str(),step.phase,step.detail.as_str()))
            .collect::<Vec<_>>();
        let live=events.iter().filter(|event|event.rid==rid)
            .map(|event|(event.task.as_str(),event.phase,event.detail.as_str())).collect::<Vec<_>>();
        assert_eq!(saved,live);
        assert_eq!(row.steps.iter().map(|step|(step.task.as_str(),step.phase,step.detail.as_str()))
            .collect::<Vec<_>>(),live);
        let identity=crate::spending::identity(account,"gjx",rid,"ns_300").unwrap();
        let state:String=db.query_row("SELECT state FROM free_reward_receipts WHERE task='goldtouch' AND identity=?",
            [&identity],|value|value.get(0)).unwrap();
        assert_eq!(state,if unknown{"attempted"}else{"confirmed"});
    }
    assert_ne!(snapshot.rows[0].history_id,snapshot.rows[1].history_id);
    let economic=Connection::open_with_flags(economic_path,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    assert_eq!(economic.query_row("SELECT COUNT(*) FROM sqlite_master WHERE type='table'",[],
        |row|row.get::<_,u32>(0)).unwrap(),0);
    for (commands,tail) in [(&first_commands,false),(&second_commands,!selected)] {
        assert_eq!(commands.iter().filter(|&&command|command==23607).count(),1);
        assert_eq!(commands.contains(&20300),tail);
    }
    assert!(events.iter().all(|event|event.server_id=="ns_300"&&event.role_name=="Fixture"));
    let phases=|rid|events.iter().filter(|event|event.rid==rid)
        .map(|event|(event.task.as_str(),event.phase)).collect::<Vec<_>>();
    assert_eq!(phases(7),vec![("goldtouch",Started),("goldtouch",Pending)]);
    let mut confirmed=vec![("goldtouch",Started),("goldtouch",Completed)];
    if !selected { confirmed.extend([("actdaily",Started),("actdaily",Completed)]); }
    assert_eq!(phases(9),confirmed);
    let wire=serde_json::to_value(&events[0]).unwrap();
    assert_eq!(wire["phase"],"started");
    assert_eq!(wire["serverId"],"ns_300");
    assert!(wire.get("roleName").is_some());
    assert!(wire.get("account").is_none()&&wire.get("evidence").is_none());
    for file in ["caretaker.protected","caretaker-events.sqlite3","caretaker-journal.protected"] {
        assert!(!root.path().join(file).exists());
    }
    assert_manual_gold_workspace(&source, settings_bytes.as_deref());
    assert_eq!(fs::read(&settings_path).unwrap(),protected_before);
    assert_eq!(fs::read(&accounts_path).unwrap(),accounts_before);
}

async fn manual_gold_peer(
    mut peer:TcpStream,started:Instant,now:u32,unknown:bool,
    mut pause:Option<(tokio::sync::oneshot::Sender<()>,tokio::sync::oneshot::Receiver<()>)>,
    observed:Option<&std::sync::Mutex<Vec<u16>>>,
)->Vec<u16>{
    let codec=Codec::bundled().unwrap();
    let mut commands=vec![];
    let mut used=0;
    loop{
        let mut header=[0u8;4];
        if tokio::time::timeout(Duration::from_secs(25),peer.read_exact(&mut header)).await.unwrap().is_err(){break;}
        let mut bytes=vec![0;u32::from_be_bytes(header) as usize];
        peer.read_exact(&mut bytes).await.unwrap();
        let command=u16::from_be_bytes(bytes[..2].try_into().unwrap());
        if command==1197{continue;}
        commands.push(command);
        if let Some(observed) = observed {
            observed.lock().unwrap().push(command);
        }
        let data=match command{
            1199=>json!({"time":u64::from(now)+started.elapsed().as_secs()}),
            10400=>json!({"quest_list":crate::tasks::daily_task_ids().into_iter().map(|id|
                json!({"id":id,"finish":2,"progress":[],"accept_time":now})).collect::<Vec<_>>() }),
            23606=>json!({"ref_time":now,"camp_type":0,"list":[
                {"id":1,"price":0,"gain":100,"num":used,"max":1},
                {"id":2,"price":20,"gain":200,"num":0,"max":10},
                {"id":3,"price":50,"gain":500,"num":0,"max":10}]}),
            23607=>{
                assert_eq!(&bytes[2..],codec.encode(command,&json!({"id":1})).unwrap());
                assert_eq!(used,0);
                if unknown{break;}
                if let Some((reached,resume))=pause.take(){
                    reached.send(()).unwrap();
                    resume.await.unwrap();
                }
                used=1;
                json!({"code":1,"id":1})
            },
            20300=>json!({"activity_box":([25,50,75,100].map(|activity|json!({"activity":activity})))}),
            _=>panic!("Unexpected command in manual daily fixture: {command}"),
        };
        peer.write_all(&friend_frame(command,data)).await.unwrap();
    }
    commands
}

fn friend_frame(command:u16,value:Value)->Vec<u8>{
    let codec=Codec::bundled().unwrap();let body=codec::encode_fields(&codec.schema.recv[&command.to_string()],&value,0).unwrap();codec::frame(command,&body).unwrap()
}
fn targets(count:u32)->Vec<Value>{(0..count).map(|n|json!({"rid":100+n,"srv_id":"ns_300"})).collect()}
#[derive(Default)]
struct FriendTrace{commands:Vec<u16>,sent:Vec<Value>}
async fn friend_peer(peer:&mut TcpStream,case:FriendCase,cancel:&CancellationToken,started:Instant)->FriendTrace{
    let mut trace=FriendTrace::default();let count=if matches!(case,FriendCase::Eleven){11}else{10};let mut remaining=targets(count);let mut accepted=Vec::<Value>::new();
    loop{
        let mut header=[0u8;4];if tokio::time::timeout(Duration::from_secs(9),peer.read_exact(&mut header)).await.unwrap().is_err(){break;}
        let size=u32::from_be_bytes(header)as usize;assert!((2..1024*1024).contains(&size));let mut bytes=vec![0;size];if peer.read_exact(&mut bytes).await.is_err(){break;}
        let command=u16::from_be_bytes(bytes[..2].try_into().unwrap());if command==1197{continue;}
        let codec=Codec::bundled().unwrap();let mut position=0;let values=codec::decode_fields(&codec.schema.send[&command.to_string()],&bytes[2..],&mut position,0).unwrap();assert_eq!(position,size-2);
        trace.commands.push(command);
        let response=match command{
            1199=>friend_frame(1199,json!({"time":u64::from(NOW)+started.elapsed().as_secs()})),
            10400=>friend_frame(10400,json!({"quest_list":[{"id":90024,"finish":0,"accept_time":NOW,"progress":[{"id":-7,"finish":0,"target":0,"target_val":1,"value":0,"ext_data":[]}]}]})),
            13300=>{let rows=accepted.iter().map(|target|json!({"rid":target["rid"],"srv_id":target["srv_id"],"is_present":0,"is_draw":0})).collect::<Vec<_>>();friend_frame(13300,json!({"present_count":0,"draw_count":0,"draw_all":0,"friend_list":rows}))},
            13311=>friend_frame(13311,json!({"friend_req_list":remaining})),
            13334=>{
                let selected=values["role_ids"].as_array().unwrap().clone();assert_eq!(selected.len(),10);assert_eq!(selected,targets(10));assert!(trace.sent.is_empty());trace.sent=selected.clone();
                let ack=friend_frame(13334,json!({"role_ids":selected}));
                if matches!(case,FriendCase::Unknown){peer.write_all(&ack).await.unwrap();cancel.cancel();continue;}
                for target in &selected{remaining.retain(|row|row!=target);}accepted=selected;ack
            },
            _=>panic!("Unexpected fixed friend native command {command}"),
        };
        if peer.write_all(&response).await.is_err(){break;}
    }trace
}
#[inline(never)]
fn friend_case(case:FriendCase)->std::pin::Pin<Box<dyn std::future::Future<Output=()>>>{Box::pin(friend_case_inner(case))}
async fn friend_case_inner(case:FriendCase){
    let root=tempfile::tempdir().unwrap();let source=root.path().join("legacy");fs::create_dir(&source).unwrap();fs::write(source.join("unattended.lock"),b"").unwrap();
    let row=json!({"dry_run":false,"onekey":false,"agree":!matches!(case,FriendCase::Disabled),"future":{"false":false,"zero":0,"empty":[]}});
    fs::write(source.join("task_params.json"),serde_json::to_vec(&json!({"friendenergy":row,"actchain":{"claim_passes":false}})).unwrap()).unwrap();
    let settings=Store::new(root.path().join("settings.protected"));let saved=settings.import_folder(None,&source).unwrap();let mut care=saved.care;
    care["daily"]["enabled"]=json!(true);care["daily"]["time"]=json!("00:00");care["daily"]["catch_up"]=json!(true);for key in ["gem","goldtouch","exploration","dispatch"]{care[key]["enabled"]=json!(false);}care["dispatch"]["idle_enabled"]=json!(false);
    settings.save_care(saved.revision.as_deref(),None,care).unwrap();let saved=settings.snapshot().unwrap();
    let account_dir=root.path().join("accounts");fs::create_dir(&account_dir).unwrap();let accounts=account_dir.join("accounts.protected");let account_store=AccountStore::new(accounts.clone());
    let mut account=NewAccount::temporary("recruit71".into(),"synthetic-password".into(),Channel::Gjx);account.binding=Some(Binding{rid:7,server_id:"ns_300".into(),name:"Fixture".into()});account_store.add(None,account).unwrap();
    let protected_before=fs::read(root.path().join("settings.protected")).unwrap();let source_before=fs::read(source.join("task_params.json")).unwrap();let account_before=fs::read(&accounts).unwrap();
    let Fixture{root,source,accounts,settings,authority,actor,peer,native_started}=Fixture::bind(root,source,accounts,settings,Purpose::Daily).await;
    let(service,admission,http)=authority.arena315_into_service().await;let runtime=RuntimeStore::new(root.path().join("caretaker.protected")).unwrap();runtime.set_enabled(None,true).unwrap();
    let before=runtime.snapshot().unwrap();let all=account_store.snapshot().unwrap();let plan=before.plan_native_complete_v8(&all.accounts,&saved.care,i64::from(NOW),&admission.daily_complete_original().unwrap()).unwrap().unwrap();
    let selection=account_store.select_batch(all.revision.as_deref(),&plan.account_ids()).unwrap();let reservation=runtime.reserve_selected(before.revision.as_deref(),&plan,&selection).unwrap();let execution=runtime.bind_daily190(&reservation,&plan,&admission,&selection).unwrap();
    let guard=selection.guard_for(&all.accounts[0].id).unwrap().unwrap();let role=crate::login::gateway::Role{rid:7,server_id:"ns_300".into(),name:"Fixture".into(),level:80};let owner=execution.select(guard,"recruit71","gjx",&role).unwrap();
    let(_,selected)=selection.into_iter().next().unwrap();service.recruit180_connected_selected_fixture(selected).await.unwrap();
    let order=owner.complete_keys_v8().unwrap().to_vec();for key in order.iter().take_while(|key|key.as_str()!="friendenergy"){owner.complete_step_not_started_v8(key).unwrap();}
    let mut peer=peer.unwrap();let cancel=CancellationToken::new();let queued=async{
        let request=service.run_daily_complete_step_v8(7,admission.clone(),owner.clone(),"friendenergy".into());tokio::pin!(request);
        let result=tokio::select!{biased;result=&mut request=>result,_=cancel.cancelled()=>{service.cancel();request.await}};service.disconnect().await;result
    };
    let(result,(),trace)=tokio::join!(queued,actor.unwrap().run(),friend_peer(&mut peer,case,&cancel,native_started));let run=result.unwrap();
    assert!(trace.commands.contains(&13300));assert!(!trace.commands.contains(&13317));let receipt=admission.reward_admission().journal_path.clone();
    let rows=if receipt.exists(){let db=Connection::open_with_flags(&receipt,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();let mut query=db.prepare("SELECT state FROM free_reward_receipts ORDER BY rowid").unwrap();let rows=query.query_map([],|row|row.get::<_,String>(0)).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();rows}else{vec![]};
    let identity=crate::spending::identity("recruit71","gjx",7,"ns_300").unwrap();
    if matches!(case,FriendCase::Unknown){
        assert!(run.pending);assert!(owner.complete_step_reported_v8("friendenergy").unwrap().is_none());assert!(owner.finish_unstarted315().is_err());assert!(execution.settle(&reservation).is_err());assert!(runtime.snapshot().unwrap().has_pending());assert_eq!(trace.sent.len(),10);assert_eq!(rows,vec!["attempted"]);
    }else{
        assert!(!run.pending,"{}",run.summary.detail);let status=owner.complete_step_reported_v8("friendenergy").unwrap().unwrap();
        match case{
            FriendCase::Eleven=>{assert_eq!(status.disposition(),crate::daily_complete::StepDisposition::Deferred);assert_eq!(status.remaining(),1);assert_eq!(run.summary.kind,crate::free_rewards::Kind::Pending);assert_eq!(run.summary.done,1);assert_eq!(run.summary.remaining_rewards,1);assert_eq!(trace.sent.len(),10);assert_eq!(rows,vec!["confirmed"]);},
            FriendCase::Ten=>{assert_eq!(status.disposition(),crate::daily_complete::StepDisposition::Confirmed);assert_eq!(status.remaining(),0);assert_eq!(run.summary.done,1);assert_eq!(run.summary.remaining_rewards,0);assert_eq!(trace.sent.len(),10);assert_eq!(rows,vec!["confirmed"]);},
            FriendCase::Disabled=>{assert_eq!(status.disposition(),crate::daily_complete::StepDisposition::ConfiguredNoAction);assert_eq!(status.remaining(),0);assert!(!trace.commands.iter().any(|command|[13311,13334].contains(command)));assert!(rows.is_empty());},
            FriendCase::Unknown=>unreachable!(),
        }
        owner.finish_unstarted315().unwrap();let settled=execution.settle(&reservation).unwrap();assert!(!settled.has_pending());assert!(settled.ledger.value()["roles"][&identity].get("daily_success_at").is_none());
        if matches!(case,FriendCase::Eleven){assert!(settled.ledger.value()["roles"][&identity]["daily_retry"].as_array().unwrap().iter().any(|key|key=="friendenergy"));}
    }
    assert_eq!(fs::read(root.path().join("settings.protected")).unwrap(),protected_before);assert_eq!(fs::read(source.join("task_params.json")).unwrap(),source_before);assert_eq!(fs::read(accounts).unwrap(),account_before);assert_eq!(http.completed().0,0);
}
