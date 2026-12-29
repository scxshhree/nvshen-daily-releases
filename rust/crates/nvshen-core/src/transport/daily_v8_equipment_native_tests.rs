//! Complete V8 equipment owners require item, objective and gross coin proof.
use super::*;
use crate::care::runtime_store::Store as RuntimeStore;
#[derive(Clone,Copy)]
enum EquipmentCase {
    Confirmed, NoMaterial, WrongProduct, WrongMaterial, Already, AfterCommit,
    ManualConfirmed, ManualLostReply, ManualReopen,
    Standalone(StandaloneCase),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum StandaloneCase {
    Confirmed,
    LostReply,
    Reopen,
    WrongProduct,
    WrongMaterial,
    NoMaterial,
    Already,
}

impl EquipmentCase {
    fn manual(self) -> bool {
        matches!(self, Self::ManualConfirmed | Self::ManualLostReply | Self::ManualReopen)
    }

    fn standalone(self) -> bool {
        matches!(self, Self::Standalone(_))
    }
}
#[tokio::test]
async fn daily_v8_equipment_actual_original_arguments_and_item_responses_confirm_one_lowest_product(){equipment_case(EquipmentCase::Confirmed).await;}
#[tokio::test]
async fn daily_v8_equipment_actual_empty_material_skips_all_previews_and_writer_private_deferred(){equipment_case(EquipmentCase::NoMaterial).await;}
#[tokio::test]
async fn daily_v8_equipment_actual_ack_daily_and_coin_without_product_keep_attempted_and_started(){equipment_case(EquipmentCase::WrongProduct).await;}
#[tokio::test]
async fn daily_v8_equipment_actual_product_without_exact_material_debit_keeps_attempted_and_started(){equipment_case(EquipmentCase::WrongMaterial).await;}
#[tokio::test]
async fn daily_v8_equipment_actual_initial_ready_native_packet_reports_satisfied_without_new_inventory_or_write(){equipment_case(EquipmentCase::Already).await;}
#[tokio::test]
async fn daily_v8_equipment_actual_after_commit_cancellation_keeps_confirmed_item_prefix_and_original_receipt(){equipment_case(EquipmentCase::AfterCommit).await;}
fn equipment_frame(command:u16,value:Value)->Vec<u8>{let codec=Codec::bundled().unwrap();let body=codec::encode_fields(&codec.schema.recv[&command.to_string()],&value,0).unwrap();codec::frame(command,&body).unwrap()}
fn objective(ready:bool)->Value{json!({"quest_list":[{"id":90024,"finish":u8::from(ready),"accept_time":NOW,"progress":[{"id":-7,"finish":u8::from(ready),"target":0,"target_val":1,"value":u32::from(ready),"ext_data":[]}]}]})}
#[derive(Default)]
struct EquipmentTrace{commands:Vec<u16>,writes:Vec<Value>,inventories:u32}
async fn equipment_peer(
    peer: &mut TcpStream,
    case: EquipmentCase,
    started: Instant,
    now: u32,
    workspace_lock: Option<&Path>,
) -> EquipmentTrace {
    let codec = Codec::bundled().unwrap();
    let root = if case.standalone() { 40302 } else { 40102 };
    let mut trace=EquipmentTrace::default();let mut attempted=false;
    let mut submitted = false;
    loop{
        let mut header=[0;4];if tokio::time::timeout(Duration::from_secs(10),peer.read_exact(&mut header)).await.unwrap().is_err(){break;}
        let size=u32::from_be_bytes(header)as usize;assert!((2..1024*1024).contains(&size));let mut bytes=vec![0;size];if peer.read_exact(&mut bytes).await.is_err(){break;}
        let command=u16::from_be_bytes(bytes[..2].try_into().unwrap());if command==1197{continue;}
        let mut position=0;let values=codec::decode_fields(&codec.schema.send[&command.to_string()],&bytes[2..],&mut position,0).unwrap();assert_eq!(position,size-2);trace.commands.push(command);
        let response=match command{
            1199=>equipment_frame(1199,json!({"time":u64::from(now)+started.elapsed().as_secs()})),
            10400 if case.manual() => {
                let mut equipment = objective(attempted)["quest_list"][0].clone();
                equipment["accept_time"] = json!(now);
                if submitted { equipment["finish"] = json!(2); }
                let rows = crate::tasks::daily_task_ids().into_iter().map(|id| {
                    if id == 90024 { equipment.clone() }
                    else { json!({"id":id,"finish":2,"accept_time":now,"progress":[]}) }
                }).collect::<Vec<_>>();
                equipment_frame(10400, json!({"quest_list":rows}))
            },
            10400=>equipment_frame(10400,objective(attempted||matches!(case,EquipmentCase::Already | EquipmentCase::Standalone(StandaloneCase::Already)))),
            10300=>equipment_frame(10302,json!({"lev":80,"activity":120,"coin":if attempted{48944}else{50000},"gold":10000,"red_gold":0})),
            10501=>{
                trace.inventories += 1;
                let material = match (case, attempted) {
                    (EquipmentCase::NoMaterial | EquipmentCase::Standalone(StandaloneCase::NoMaterial), _) => 0,
                    (EquipmentCase::WrongMaterial | EquipmentCase::Standalone(StandaloneCase::WrongMaterial), true) => 1,
                    (_, true) => 0,
                    (_, false) => 3,
                };
                let product = u32::from(case.standalone()) + u32::from(
                    attempted && !matches!(case, EquipmentCase::WrongProduct | EquipmentCase::Standalone(StandaloneCase::WrongProduct)),
                );
                let mut items = vec![json!({"id":1,"base_id":root-1,"quantity":material})];
                if case.standalone() {
                    items.push(json!({"id":3,"base_id":40101,"quantity":3}));
                }
                let mut response=equipment_frame(10501,json!({"volume":100,"open_times":0,"item_list":items}));
                // The original response can be split; these are separate real
                // received native frames, never a caller supplied totals map.
                response.extend(equipment_frame(10505,json!({"item_list":[{"id":2,"base_id":root,"quantity":product}]})));response
            },
            11079=>{assert_eq!(values,json!({"base_id":root,"num":1}));equipment_frame(11079,json!({"type":0,"coin":1056,"list":[{"bid":root,"num":1}]}))},
            11080=>{
                assert!(!matches!(case, EquipmentCase::ManualReopen | EquipmentCase::Standalone(StandaloneCase::Reopen)), "resent an unresolved production request");
                assert_eq!(values,json!({"base_id":root,"num":1}));assert!(!attempted);attempted=true;trace.writes.push(values);
                if let Some(lock) = workspace_lock {
                    let competing = fs::File::options().read(true).write(true).open(lock).unwrap();
                    assert!(fs2::FileExt::try_lock_exclusive(&competing).is_err());
                }
                if matches!(case, EquipmentCase::ManualLostReply | EquipmentCase::Standalone(StandaloneCase::LostReply)) {
                    peer.shutdown().await.unwrap();
                    break;
                }
                let mut response=equipment_frame(10305,json!({"assets":[{"label":1,"val":48944}]}));response.extend(equipment_frame(11080,json!({"result":1,"msg":""})));response
            },
            10406 if matches!(case, EquipmentCase::ManualConfirmed) => {
                assert!(attempted && !submitted);
                assert_eq!(values, json!({"id":90024}));
                submitted = true;
                equipment_frame(10406, json!({"flag":1,"id":90024,"msg":""}))
            },
            20300 if matches!(case, EquipmentCase::ManualConfirmed) => equipment_frame(20300,
                json!({"activity_box":([25,50,75,100].map(|activity| json!({"activity":activity})))})),
            _=>panic!("Unexpected original equipment native command {command}"),
        };if peer.write_all(&response).await.is_err(){break;}
    }trace
}
#[inline(never)]
fn equipment_case(case:EquipmentCase)->std::pin::Pin<Box<dyn std::future::Future<Output=()>>>{Box::pin(equipment_case_inner(case))}
async fn equipment_case_inner(case:EquipmentCase){
    let root=tempfile::tempdir().unwrap();let source=root.path().join("legacy");fs::create_dir(&source).unwrap();fs::write(source.join("unattended.lock"),b"").unwrap();
    let original=json!({"dry_run":true,"base_id":40103,"num":0,"times":0,"one_key":true,"daily_only":false,"future":{"flag":false,"zero":0,"empty":[]}});
    fs::write(source.join("task_params.json"),serde_json::to_vec(&json!({"equipmake":original,"actchain":{"claim_passes":false}})).unwrap()).unwrap();
    let settings=Store::new(root.path().join("settings.protected"));let saved=settings.import_folder(None,&source).unwrap();let mut care=saved.care;
    care["daily"]["enabled"]=json!(true);care["daily"]["time"]=json!("00:00");care["daily"]["catch_up"]=json!(true);for key in ["gem","goldtouch","exploration","dispatch"]{care[key]["enabled"]=json!(false);}care["dispatch"]["idle_enabled"]=json!(false);
    settings.save_care(saved.revision.as_deref(),None,care).unwrap();let saved=settings.snapshot().unwrap();
    let account_dir=root.path().join("accounts");fs::create_dir(&account_dir).unwrap();let accounts=account_dir.join("accounts.protected");let account_store=AccountStore::new(accounts.clone());let mut account=NewAccount::temporary("recruit71".into(),"synthetic-password".into(),Channel::Gjx);account.binding=Some(Binding{rid:7,server_id:"ns_300".into(),name:"Fixture".into()});account_store.add(None,account).unwrap();
    let protected_before=fs::read(root.path().join("settings.protected")).unwrap();let source_before=fs::read(source.join("task_params.json")).unwrap();
    let Fixture{root,source,accounts:_,settings,authority,actor,peer,native_started}=Fixture::bind(root,source,accounts,settings,Purpose::Daily).await;
    let(service,admission,http)=authority.arena315_into_service().await;let service=Arc::new(service);let runtime=RuntimeStore::new(root.path().join("caretaker.protected")).unwrap();runtime.set_enabled(None,true).unwrap();
    let before=runtime.snapshot().unwrap();let all=account_store.snapshot().unwrap();let plan=before.plan_native_complete_v8(&all.accounts,&saved.care,i64::from(NOW),&admission.daily_complete_original().unwrap()).unwrap().unwrap();
    let selection=account_store.select_batch(all.revision.as_deref(),&plan.account_ids()).unwrap();let reservation=runtime.reserve_selected(before.revision.as_deref(),&plan,&selection).unwrap();let execution=runtime.bind_daily190(&reservation,&plan,&admission,&selection).unwrap();let guard=selection.guard_for(&all.accounts[0].id).unwrap().unwrap();let role=crate::login::gateway::Role{rid:7,server_id:"ns_300".into(),name:"Fixture".into(),level:80};let owner=execution.select(guard,"recruit71","gjx",&role).unwrap();
    let(_,selected)=selection.into_iter().next().unwrap();service.recruit180_connected_selected_fixture(selected).await.unwrap();let order=owner.complete_keys_v8().unwrap().to_vec();for key in order.iter().take_while(|key|key.as_str()!="equipmake"){owner.complete_step_not_started_v8(key).unwrap();}
    let identity=crate::spending::identity("recruit71","gjx",7,"ns_300").unwrap();let original_source=admission.reward_admission().legacy_source.as_ref().unwrap();assert_eq!(original_source,&source.canonicalize().unwrap());let journal=crate::economic::Journal::for_role(&original_source.join("diamond_spending.sqlite3"),&identity,7,"ns_300").unwrap();
    let hook_fired=Arc::new(std::sync::atomic::AtomicBool::new(false));
    let _hook=if matches!(case,EquipmentCase::AfterCommit){let service=service.clone();let observed=hook_fired.clone();Some(crate::economic::equipment_daily_selected::testing::install(&journal,crate::economic::equipment_daily_selected::testing::Point::AfterCommit,move||{observed.store(true,std::sync::atomic::Ordering::SeqCst);service.cancel();}))}else{None};
    let mut peer=peer.unwrap();let queued=async{let result=service.run_daily_complete_step_v8(7,admission.clone(),owner.clone(),"equipmake".into()).await;service.disconnect().await;result};
    let(result,(),trace)=tokio::join!(queued,actor.unwrap().run(),equipment_peer(&mut peer,case,native_started,NOW,None));
    assert_eq!(hook_fired.load(std::sync::atomic::Ordering::SeqCst),matches!(case,EquipmentCase::AfterCommit));
    assert!(trace.writes.len()<=1);let path=source.join("diamond_spending.sqlite3");
    let rows=if path.exists(){let db=Connection::open_with_flags(&path,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();let present:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='equipment_daily_selected_v1')",[],|row|row.get(0)).unwrap();
        if present{let mut query=db.prepare("SELECT state,quote_json,terminal_json FROM equipment_daily_selected_v1 ORDER BY rowid").unwrap();let value=query.query_map([],|row|Ok((row.get::<_,String>(0)?,row.get::<_,String>(1)?,row.get::<_,Option<String>>(2)?))).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();value}else{vec![]}
    }else{vec![]};
    if matches!(case,EquipmentCase::WrongProduct|EquipmentCase::WrongMaterial){assert!(result.is_err());assert!(owner.complete_step_reported_v8("equipmake").unwrap().is_none());assert!(execution.settle(&reservation).is_err());assert!(runtime.snapshot().unwrap().has_pending());assert_eq!(rows.len(),1);assert_eq!(rows[0].0,"attempted");assert_eq!(trace.writes.len(),1);}
    else{
        let run=result.unwrap();assert!(!run.pending,"{}",run.summary.detail);let status=owner.complete_step_reported_v8("equipmake").unwrap().unwrap();
        match case{
            EquipmentCase::Confirmed|EquipmentCase::AfterCommit=>{assert_eq!(trace.inventories,2);assert_eq!(trace.writes.len(),1);assert_eq!(rows.len(),1);assert_eq!(rows[0].0,"confirmed");assert_eq!(run.summary.done,1);let quote:crate::equipment_daily_selected::StoredQuote=serde_json::from_str(&rows[0].1).unwrap();assert_eq!(quote.complete_daily_v8.as_ref().unwrap()["original"],original);assert!(quote.inventory_v8.is_some());let terminal:Value=serde_json::from_str(rows[0].2.as_deref().unwrap()).unwrap();assert!(terminal.is_object());if matches!(case,EquipmentCase::AfterCommit){assert_eq!(status.disposition(),crate::daily_complete::StepDisposition::ReadFailed);}else{assert_eq!(status.disposition(),crate::daily_complete::StepDisposition::Confirmed);}},
            EquipmentCase::NoMaterial=>{assert_eq!(status.disposition(),crate::daily_complete::StepDisposition::Deferred);assert_eq!(status.remaining(),1);assert!(trace.writes.is_empty());assert!(!trace.commands.contains(&11079));assert!(rows.is_empty());},
            EquipmentCase::Already=>{assert_eq!(status.disposition(),crate::daily_complete::StepDisposition::AlreadySatisfied);assert_eq!(status.remaining(),0);assert!(trace.writes.is_empty());assert_eq!(trace.inventories,0);assert!(rows.is_empty());},_=>unreachable!(),
        }
        owner.finish_unstarted315().unwrap();let settled=execution.settle(&reservation).unwrap();assert!(!settled.has_pending());assert!(settled.ledger.value()["roles"][&identity].get("daily_success_at").is_none());
    }
    assert_eq!(fs::read(root.path().join("settings.protected")).unwrap(),protected_before);assert_eq!(fs::read(source.join("task_params.json")).unwrap(),source_before);assert_eq!(http.completed().0,0);
}

#[tokio::test]
async fn manual_daily_local_workspace_equipment_confirms_minimum_and_submits_objective() {
    manual_equipment_case(false).await;
}

#[tokio::test]
async fn manual_daily_local_workspace_equipment_lost_reply_is_not_replayed_by_alias_next_day() {
    manual_equipment_case(true).await;
}

#[inline(never)]
fn manual_equipment_case(lost_reply: bool) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()>>> {
    Box::pin(manual_equipment_case_inner(lost_reply))
}

async fn manual_equipment_case_inner(lost_reply: bool) {
    use crate::login::service::ManualDailyPhase::{Completed, Pending, Started};
    use crate::free_rewards::Kind;

    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("legacy");
    let settings_path = root.path().join("settings.protected");
    let settings = Store::new(settings_path.clone());
    let saved = settings.create_local_workspace(None).unwrap();
    let original = json!({"dry_run":true,"base_id":40103,"num":0,"times":0});
    let saved = settings.save_task(saved.revision.as_deref(), "equipmake", original.clone()).unwrap();
    // Keep the persisted one-key selection focused on this producer and its finalizer.
    settings.inject_external_change_for_test(saved.revision.as_deref(), |document| {
        document["params"]["actchain"] = json!({"retry_keys":["equipmake"]});
    }).unwrap();
    let settings_before = fs::read(&settings_path).unwrap();

    let accounts_path = root.path().join("accounts.protected");
    let accounts = AccountStore::new(accounts_path.clone());
    let mut revision = None;
    for account in ["recruit71", "equipment-alias"] {
        let mut account = NewAccount::temporary(account.into(), "synthetic-password".into(), Channel::Gjx);
        account.binding = Some(Binding{rid:7,server_id:"ns_300".into(),name:"Fixture".into()});
        revision = accounts.add(revision.as_deref(), account).unwrap().revision;
    }
    let accounts_before = fs::read(&accounts_path).unwrap();
    let history = crate::history::Store::new(&root.path().join("run-history-v1.sqlite3"));
    let spending = source.join("diamond_spending.sqlite3");

    let case = if lost_reply { EquipmentCase::ManualLostReply } else { EquipmentCase::ManualConfirmed };
    let (batch, trace) = Box::pin(run_local_equipment(root.path(), "recruit71", NOW, case)).await;
    assert_eq!(trace.writes, [json!({"base_id":40102,"num":1})],
        "{:?}: {:?}", batch.stop_reason, trace.commands);
    let record = history.get(batch.history_id.as_deref().unwrap()).unwrap().unwrap();
    let phases = record.steps.iter().map(|row| (row.task.as_str(),row.phase)).collect::<Vec<_>>();
    let db = Connection::open_with_flags(&spending, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let (identity, state, quote, terminal, unknown): (String,String,String,Option<String>,String) = db.query_row(
        "SELECT identity,state,quote_json,terminal_json,unknown_json FROM equipment_daily_selected_v1",
        [], |row| Ok((row.get(0)?,row.get(1)?,row.get(2)?,row.get(3)?,row.get(4)?)),
    ).unwrap();
    assert_eq!(identity, crate::spending::identity("recruit71","gjx",7,"ns_300").unwrap());
    let quote: crate::equipment_daily_selected::StoredQuote = serde_json::from_str(&quote).unwrap();
    assert_eq!(quote.root, 40102);
    assert_eq!(quote.complete_daily_v8.as_ref().unwrap()["original"], original);
    assert!(quote.inventory_v8.is_some());
    drop(db);
    let unknown: Vec<Value> = serde_json::from_str(&unknown).unwrap();
    assert!(ledger(&spending).is_empty(), "equipment crafting must not record diamond spending");
    if lost_reply {
        assert_eq!(phases, [("equipmake",Started), ("equipmake",Pending)]);
        assert_eq!(state, "attempted");
        assert!(terminal.is_none());
        assert_eq!(unknown.len(), 1);
        assert_eq!(unknown[0]["evidence"]["stage"], "mutation");
        assert_eq!(unknown[0]["business_confirmed"], false);
        assert!(!trace.commands.iter().any(|cmd| [10406,20300].contains(cmd)));
        let before = fs::read(&spending).unwrap();
        let (next, next_trace) = Box::pin(run_local_equipment(
            root.path(), "equipment-alias", NOW + 86400, EquipmentCase::ManualReopen,
        )).await;
        assert!(next.remaining.contains(&"equipmake".into()), "{:?}", next.stop_reason);
        let record = history.get(next.history_id.as_deref().unwrap()).unwrap().unwrap();
        assert_eq!(record.steps.iter().map(|row| (row.task.as_str(),row.phase)).collect::<Vec<_>>(),
            [("equipmake",Started), ("equipmake",Pending)]);
        assert!(next_trace.commands.contains(&10400));
        assert!(!next_trace.commands.iter().any(|cmd| [11079,11080,10406,20300].contains(cmd)));
        assert_eq!(fs::read(&spending).unwrap(), before);
    } else {
        assert_eq!(phases, [("equipmake",Started), ("equipmake",Completed),
            ("actdaily",Started), ("actdaily",Completed)],
            "receipt={state}; detail={}; stop={:?}; commands={:?}",
            batch.results[0].detail, batch.stop_reason, trace.commands);
        assert_eq!(batch.results[0].kind, Kind::Completed);
        assert_eq!(batch.results[0].done, 1);
        assert!(batch.remaining.is_empty(), "{:?}: {:?}", batch.stop_reason, trace.commands);
        assert_eq!(trace.inventories, 2);
        let craft = trace.commands.iter().position(|&command| command == 11080).unwrap();
        let submit = trace.commands.iter().position(|&command| command == 10406).unwrap();
        assert!(craft < submit);
        assert_eq!(state, "confirmed");
        assert!(terminal.is_some() && unknown.is_empty());
    }
    assert_eq!(fs::read(&settings_path).unwrap(), settings_before);
    assert_eq!(fs::read(&accounts_path).unwrap(), accounts_before);
    assert!(!source.join("task_params.json").exists());
    assert!(!source.join("unattended.json").exists());
}

async fn run_local_equipment(
    root: &Path, account: &str, now: u32, case: EquipmentCase,
) -> (crate::tasks::Batch, EquipmentTrace) {
    let settings = Store::new(root.join("settings.protected"));
    let admission = ExecutionAdmission::load(
        &settings, settings.snapshot().unwrap().revision.as_deref(), &root.join("free-rewards-v1.sqlite3"),
    ).unwrap();
    let accounts = AccountStore::new(root.join("accounts.protected"));
    let saved = accounts.snapshot().unwrap();
    let id = &saved.accounts.iter().find(|row| row.account == account).unwrap().id;
    let selection = accounts.select_batch(saved.revision.as_deref(), std::slice::from_ref(id)).unwrap();
    let guard = selection.guard_for(id).unwrap().unwrap();
    let (session, mut actor, mut peer, scope, _) =
        crate::transport::close_diagnostic_tests::seeded_actor274(7, now).await;
    actor.heartbeat_interval = Duration::from_secs(600);
    let clock = actor.native_clock.as_ref().unwrap();
    let started = clock.sampled_at_for_test();
    let clock = clock.observation(session.scope_nonce()).unwrap();
    let role = crate::login::gateway::Role{rid:7,server_id:"ns_300".into(),name:"Fixture".into(),level:80};
    let purpose = if case.standalone() { Purpose::Manual } else { Purpose::Daily };
    let authority = Authority::selected_account274(
        &root.join("leases"), session, scope, clock, Constraints::role_day(), admission,
        guard, purpose, role, account,
    ).await;
    let (service, admission, http) = authority.arena315_into_service().await;
    http.repeat_first_pending_for_fixture(2);
    let run = async {
        let result = if case.standalone() {
            service.run_prepared_tasks(vec!["equipmake".into()], 7, 7, "ns_300".into(), admission).await
        } else {
            service.run_manual_daily(7, 7, "ns_300".into(), admission, false).await
        };
        service.disconnect().await;
        result
    };
    let lock = root.join("legacy").join("unattended.lock");
    let (batch, (), trace) = tokio::join!(
        Box::pin(run), Box::pin(actor.run()), Box::pin(equipment_peer(
            &mut peer, case, started, now, case.standalone().then_some(&lock),
        )),
    );
    (batch.unwrap(), trace)
}

#[tokio::test]
async fn standalone_local_workspace_equipment_confirms_saved_recipe_and_item_debit() {
    Box::pin(standalone_equipment_case(StandaloneCase::Confirmed)).await;
}

#[tokio::test]
async fn standalone_local_workspace_equipment_lost_reply_preserves_attempt_across_alias_and_day() {
    Box::pin(standalone_equipment_case(StandaloneCase::LostReply)).await;
}

#[tokio::test]
async fn standalone_local_workspace_equipment_ack_without_exact_item_deltas_remains_unknown() {
    for case in [StandaloneCase::WrongMaterial, StandaloneCase::WrongProduct] {
        Box::pin(standalone_equipment_case(case)).await;
    }
}

#[tokio::test]
async fn standalone_local_workspace_equipment_dry_run_and_no_work_remain_read_only() {
    for (dry, case) in [
        (true, StandaloneCase::Already),
        (false, StandaloneCase::Already),
        (false, StandaloneCase::NoMaterial),
    ] {
        let workspace = EquipmentWorkspace::new(dry);
        let (batch, trace) = Box::pin(run_local_equipment(
            workspace.root.path(), "recruit71", NOW, EquipmentCase::Standalone(case),
        )).await;
        let summary = &batch.results[0];
        if dry {
            assert_eq!(summary.kind, crate::free_rewards::Kind::Ready, "{}", summary.detail);
            assert!(trace.commands.contains(&11079));
        } else {
            assert_eq!(summary.kind, crate::free_rewards::Kind::Skipped, "{}", summary.detail);
            assert!(!trace.commands.contains(&11079));
        }
        assert_eq!(summary.done, 0, "{}", summary.detail);
        assert_eq!(trace.inventories, u32::from(dry || case == StandaloneCase::NoMaterial));
        assert!(trace.writes.is_empty());
        assert!(!workspace.spending.exists());
        workspace.assert_unchanged();
    }
}

struct EquipmentWorkspace {
    root: tempfile::TempDir,
    saved: Value,
    spending: std::path::PathBuf,
    settings_before: Vec<u8>,
    accounts_before: Vec<u8>,
}

impl EquipmentWorkspace {
    fn new(dry: bool) -> Self {
        let root = tempfile::tempdir().unwrap();
        let settings_path = root.path().join("settings.protected");
        let accounts_path = root.path().join("accounts.protected");
        let store = Store::new(settings_path.clone());
        let revision = store.create_local_workspace(None).unwrap().revision;
        let saved = json!({"dry_run":dry,"base_id":40302,"num":1,"times":1});
        store.save_task(revision.as_deref(), "equipmake", saved.clone()).unwrap();
        let store = AccountStore::new(accounts_path.clone());
        let mut revision = None;
        for account in ["recruit71", "equipment-alias"] {
            let mut account = NewAccount::temporary(account.into(), "synthetic-password".into(), Channel::Gjx);
            account.binding = Some(Binding { rid: 7, server_id: "ns_300".into(), name: "Fixture".into() });
            revision = store.add(revision.as_deref(), account).unwrap().revision;
        }
        Self {
            spending: root.path().join("legacy").join("diamond_spending.sqlite3"),
            settings_before: fs::read(settings_path).unwrap(),
            accounts_before: fs::read(accounts_path).unwrap(),
            root,
            saved,
        }
    }

    fn assert_unchanged(&self) {
        assert_eq!(fs::read(self.root.path().join("settings.protected")).unwrap(), self.settings_before);
        assert_eq!(fs::read(self.root.path().join("accounts.protected")).unwrap(), self.accounts_before);
        assert!(!self.root.path().join("legacy").join("task_params.json").exists());
    }
}

async fn standalone_equipment_case(case: StandaloneCase) {
    use crate::{
        free_rewards::Kind,
        login::service::ManualDailyPhase::{Completed, Pending, Started},
    };

    let workspace = EquipmentWorkspace::new(false);
    let root = workspace.root.path();
    let history = crate::history::Store::new(&root.join("run-history-v1.sqlite3"));
    let (batch, trace) = Box::pin(run_local_equipment(
        root, "recruit71", NOW, EquipmentCase::Standalone(case),
    )).await;
    assert_eq!(trace.writes, [json!({"base_id":40302,"num":1})],
        "{:?}: {:?}", batch.stop_reason, trace.commands);
    assert!(!trace.commands.iter().any(|command| matches!(command, 10406 | 20300)));
    assert_eq!(trace.inventories, if case == StandaloneCase::LostReply { 1 } else { 2 });
    assert_eq!(batch.results.len(), 1);
    let summary = &batch.results[0];
    let record = history.get(batch.history_id.as_deref().unwrap()).unwrap().unwrap();
    let phases = record.steps.iter().map(|step| (step.task.as_str(), step.phase)).collect::<Vec<_>>();
    let db = Connection::open_with_flags(&workspace.spending, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let (identity, state, quote, terminal, unknown): (String, String, String, Option<String>, String) =
        db.query_row("SELECT identity,state,quote_json,terminal_json,unknown_json FROM equipment_daily_selected_v1",
            [], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?))).unwrap();
    assert_eq!(db.query_row("SELECT COUNT(*) FROM equipment_daily_selected_v1", [], |row| row.get::<_, u32>(0)).unwrap(), 1);
    drop(db);
    assert_eq!(identity, crate::spending::identity("recruit71", "gjx", 7, "ns_300").unwrap());
    let quote: crate::equipment_daily_selected::StoredQuote = serde_json::from_str(&quote).unwrap();
    assert_eq!(quote.root, 40302);
    assert!(quote.complete_daily_v8.is_none());
    assert_eq!(quote.options, Some(workspace.saved.clone()));
    assert!(quote.inventory_v8.is_some());
    let unknown: Vec<Value> = serde_json::from_str(&unknown).unwrap();

    if case == StandaloneCase::Confirmed {
        assert_eq!(summary.kind, Kind::Completed, "{}", summary.detail);
        assert_eq!(summary.done, 1);
        assert!(batch.remaining.is_empty());
        assert_eq!(phases, [("equipmake", Started), ("equipmake", Completed)]);
        assert_eq!(state, "confirmed");
        assert!(unknown.is_empty());
        let mut terminal: Value = serde_json::from_str(&terminal.unwrap()).unwrap();
        assert_eq!(terminal["kind"], "EquipmentDailyServerSelectedConfirmedV1");
        let terminal: crate::equipment_daily_selected::StoredTerminal =
            serde_json::from_value(terminal["proof"].take()).unwrap();
        let proof = terminal.validate(&quote).unwrap();
        assert_eq!(proof["confirmedCoinDebit"], 1056);
        assert_eq!(proof["materialBid"], 40301);
        assert_eq!(proof["materialDebit"], 3);
        assert_eq!(proof["productBid"], 40302);
        assert_eq!(proof["productIncrement"], 1);
        assert_eq!(record.results[0].done, 1);
        assert_eq!(record.results[0].kind, Kind::Completed);
        assert!(summary.evidence.iter().any(|proof| {
            proof["materialQuantityDecreaseConfirmed"] == true && proof["outputItemIncrementConfirmed"] == true
        }));
    } else {
        assert!(matches!(summary.kind, Kind::Failed | Kind::Pending), "{}", summary.detail);
        assert_eq!(summary.done, 0);
        assert_eq!(phases, [("equipmake", Started), ("equipmake", Pending)]);
        assert!(record.verification.iter().any(|proof| proof.task == "equipmake" && proof.write_result_unknown));
        assert_eq!(state, "attempted");
        assert!(terminal.is_none());
        assert_eq!(unknown.len(), 1);
        assert_eq!(unknown[0]["business_confirmed"], false);
        assert_eq!(unknown[0]["evidence"]["stage"], if case == StandaloneCase::LostReply { "mutation" } else { "proof" });
        if case == StandaloneCase::LostReply {
            let before = fs::read(&workspace.spending).unwrap();
            let (retry, trace) = Box::pin(run_local_equipment(
                root, "equipment-alias", NOW + 86400, EquipmentCase::Standalone(StandaloneCase::Reopen),
            )).await;
            assert_eq!(retry.results[0].done, 0);
            assert!(matches!(retry.results[0].kind, Kind::Failed | Kind::Pending));
            assert!(!trace.commands.iter().any(|command| matches!(command, 10400 | 10501 | 11079 | 11080)));
            assert_eq!(fs::read(&workspace.spending).unwrap(), before);
        }
    }
    assert!(ledger(&workspace.spending).is_empty());
    workspace.assert_unchanged();
}
