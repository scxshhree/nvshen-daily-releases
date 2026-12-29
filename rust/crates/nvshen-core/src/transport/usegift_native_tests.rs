//! Authored actual public service/Actor/TCP/SQLite regressions; all UNRUN.
use super::*;
use crate::free_rewards::Kind;
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
enum Fault {None,LateGoldDelta,LateCoinDelta,LateRewardRevert,OwnPush,DuplicateBase,DuplicateSupplement,ConflictSupplement,Partial,Malformed,LateBag,MissingAck,SecondUnknown,
    WrongAck,GiftMissing,RewardMissing,Unrelated,Gold,Coin,Level,ChangedFresh,AfterAckSource,CrossDay,DuplicateAck}
struct GiftWorld {items:Vec<Value>,wallet:Value,rid:u32,now:u32,uses:u32,bags:u32,reward:u32,also_reward:Option<u32>,abandon:Option<Arc<tokio::sync::Notify>>,workspace_lock:Option<PathBuf>}
fn gift_item(id:u32,bid:u32,quantity:u32,pos:u32)->Value {
    let codec=Codec::bundled().unwrap();let fields=&codec.schema.recv["10500"].iter().find(|field|field.name=="item_list").unwrap().fields;
    let mut row=defaults(fields);row["id"]=json!(id);row["base_id"]=json!(bid);row["quantity"]=json!(quantity);row["pos"]=json!(pos);row
}
fn gift_update(item:&Value)->Vec<u8> {
    let codec=Codec::bundled().unwrap();let fields=&codec.schema.recv["10512"].iter().find(|field|field.name=="item_list").unwrap().fields;
    let mut update=defaults(fields);
    for field in fields {if let Some(value)=item.get(&field.name) {update[&field.name]=value.clone();}}
    update["storage"]=json!(1);frame(10512,json!({"item_list":[update]}))
}
impl GiftWorld {
    fn new(rid:u32,quantity:u32,reward:u32)->Self {let mut wallet=ArenaWorld235::new(1).wallet;wallet["gold"]=json!(10000);wallet["coin"]=json!(20000);wallet["lev"]=json!(80);
        Self {items:vec![gift_item(945,39158,quantity,1),gift_item(946,17210,2,2),gift_item(947,10004,5,3)],
        wallet,rid,now:NOW,uses:0,bags:0,reward,also_reward:None,abandon:None,workspace_lock:None}}
    fn use_one(&mut self,fault:Fault,instance:u32) {
        self.uses+=1;
        if fault!=Fault::GiftMissing {let row=self.items.iter_mut().find(|row|row["id"]==instance).unwrap();row["quantity"]=json!(row["quantity"].as_u64().unwrap()-1);}
        if fault!=Fault::RewardMissing {
            if let Some(row)=self.items.iter_mut().find(|row|row["base_id"]==self.reward) {row["quantity"]=json!(row["quantity"].as_u64().unwrap()+1);}
            else {self.items.push(gift_item(2000+self.reward,self.reward,1,4));}
            if let Some(reward)=self.also_reward {self.items.push(gift_item(30000+self.uses,reward,1,5+self.uses));}
        }
        match fault {Fault::Unrelated=>self.items.iter_mut().find(|row|row["id"]==947).unwrap()["pos"]=json!(99),
            Fault::Gold=>self.wallet["gold"]=json!(self.wallet["gold"].as_u64().unwrap()-1),Fault::Coin=>self.wallet["coin"]=json!(self.wallet["coin"].as_u64().unwrap()-1),
            Fault::Level=>self.wallet["lev"]=json!(self.wallet["lev"].as_u64().unwrap()+1),Fault::CrossDay=>self.now+=86400,_=>{}}
    }
}
#[derive(Default)]
struct GiftTrace {commands:Vec<u16>,uses:Vec<Value>}
async fn gift_peer(peer:&mut TcpStream,world:&mut GiftWorld,fault:Fault,started:Instant,source:&Path)->GiftTrace {
    let mut trace=GiftTrace::default();
    loop {
        let mut header=[0u8;4];let read=tokio::time::timeout(Duration::from_secs(95),peer.read_exact(&mut header)).await.expect("gift original90s watchdog");if read.is_err(){break;}
        let length=u32::from_be_bytes(header) as usize;assert!((2..16*1024*1024).contains(&length));let mut bytes=vec![0;length];if peer.read_exact(&mut bytes).await.is_err(){break;}
        let command=u16::from_be_bytes(bytes[..2].try_into().unwrap());if command==1197 {continue;}
        trace.commands.push(command);let request=Request111 {command,body:bytes[2..].to_vec(),complete:true,signature:needs_signature(command)};let value=decoded(&request);
        let reply=match command {
            1199=>frame(1199,json!({"time":world.now+started.elapsed().as_secs() as u32})),
            10300=>{
                let mut bytes=frame(10301,json!({"rid":world.rid,"srv_id":"ns_300","name":"Fixture","lev":world.wallet["lev"]}));bytes.extend(frame(10302,world.wallet.clone()));
                if fault==Fault::LateBag&&world.uses==0 {bytes.extend(frame(10504,json!({"item_list":[]})));}
                if world.uses>0 {
                    if matches!(fault,Fault::LateGoldDelta|Fault::LateCoinDelta) {
                        let (label,key)=if fault==Fault::LateGoldDelta {(3,"gold")}else{(1,"coin")};
                        bytes.extend(frame(10305,json!({"assets":[{"label":label,"val":world.wallet[key].as_u64().unwrap()-1}]})));
                    }
                    if fault==Fault::LateRewardRevert {
                        let mut reverted=world.items.iter().find(|row|row["base_id"]==world.reward).unwrap().clone();
                        reverted["quantity"]=json!(reverted["quantity"].as_u64().unwrap()-1);
                        bytes.extend(gift_update(&reverted));
                    }
                }
                bytes
            },
            10500=>{
                world.bags+=1;let mut items=world.items.clone();if fault==Fault::ChangedFresh&&world.bags==2 {items[0]["quantity"]=json!(9);}
                let mut base=frame(10500,json!({"volume":100,"open_times":0,"item_list":[items[0].clone()]}));
                if fault==Fault::Malformed&&world.bags==1 {base.push(0);let size=u32::from_be_bytes(base[..4].try_into().unwrap())+1;base[..4].copy_from_slice(&size.to_be_bytes());}
                if fault==Fault::DuplicateBase&&world.bags==1 {base.extend(base.clone());}
                let mut supplement=items[1..].to_vec();if fault==Fault::ConflictSupplement&&world.bags==1 {let mut row=items[0].clone();row["quantity"]=json!(99);supplement.push(row);}
                base.extend(frame(10504,json!({"item_list":supplement})));
                if fault==Fault::DuplicateSupplement&&world.bags==1 {base.extend(frame(10504,json!({"item_list":items[1..]})));}
                if fault==Fault::Partial&&world.bags==1 {base.extend([0u8,0,0]);}base
            },
            10515=>{
                if let Some(path)=&world.workspace_lock {
                    let lock=fs::File::options().read(true).write(true).open(path).unwrap();
                    assert!(fs2::FileExt::try_lock_exclusive(&lock).is_err());
                }
                trace.uses.push(value.clone());let expected=world.items.iter().filter(|row|row["base_id"]==39158&&row["quantity"].as_u64().unwrap()>0).map(|row|row["id"].as_u64().unwrap()).min().unwrap();assert_eq!(value["id"],expected);assert_eq!(value["quantity"],1);
                let mut args=vec![json!({"name":1,"value":world.reward,"str":""})];
                if let Some(reward)=world.also_reward {args.push(json!({"name":1,"value":reward,"str":""}));}
                args.push(json!({"name":2,"value":if world.reward==17210{1}else{2},"str":""}));assert_eq!(value["args"],json!(args));
                world.use_one(fault,value["id"].as_u64().unwrap() as u32);
                if fault==Fault::AfterAckSource {equal_replace(&source.join("task_params.json"));}
                if fault==Fault::MissingAck||fault==Fault::SecondUnknown&&world.uses==2 {continue;}
                let mut bytes=frame(10515,json!({"flag":if fault==Fault::WrongAck {0}else{1},"base_id":39158,"msg":""}));
                if fault==Fault::DuplicateAck {bytes.extend(bytes.clone());}
                if fault==Fault::OwnPush {
                    bytes.extend(frame(10305,json!({"assets":[{"label":3,"val":world.wallet["gold"]},{"label":1,"val":world.wallet["coin"]}]})));
                    for item in &world.items {bytes.extend(gift_update(item));}
                }
                bytes
            },
            _=>panic!("unexpected gift request {command}"),
        };
        if peer.write_all(&reply).await.is_err(){break;}
        if command==10515 {if let Some(signal)=world.abandon.take() {signal.notify_one();}}
    }
    trace
}
#[inline(never)]
fn gift_fixture(options:Value,rid:u32)->std::pin::Pin<Box<dyn std::future::Future<Output=Fixture>>> {Box::pin(gift_fixture_inner(options,rid))}
async fn gift_fixture_inner(options:Value,rid:u32)->Fixture {
    Box::pin(gift_fixture_source(options,rid,None,NOW)).await
}
async fn gift_fixture_source(options:Value,rid:u32,shared:Option<PathBuf>,epoch:u32)->Fixture {
    let root=tempfile::tempdir().unwrap();let existing=shared.is_some();let source=shared.unwrap_or_else(||root.path().join("legacy"));
    if !existing {fs::create_dir(&source).unwrap();fs::write(source.join("task_params.json"),serde_json::to_vec(&json!({"arena":options235(0),"usegift":options})).unwrap()).unwrap();fs::write(source.join("unattended.lock"),b"").unwrap();}
    let settings=Store::new(root.path().join("settings.protected"));settings.import_folder(None,&source).unwrap();
    let directory=root.path().join("accounts");fs::create_dir(&directory).unwrap();let accounts=directory.join("accounts.protected");let account_store=AccountStore::new(accounts.clone());
    let mut row=NewAccount::temporary("recruit71".into(),"synthetic-password".into(),Channel::Gjx);row.binding=Some(Binding {rid,server_id:"ns_300".into(),name:"Fixture".into()});
    let saved=account_store.add(None,row).unwrap();let id=saved.accounts[0].id.clone();let selection=account_store.select_batch(saved.revision.as_deref(),&[id.clone()]).unwrap();let guard=selection.guard_for(&id).unwrap().unwrap();
    let saved=settings.snapshot().unwrap();let execution=ExecutionAdmission::load(&settings,saved.revision.as_deref(),&root.path().join("free-rewards-v1.sqlite3")).unwrap();
    let (session,mut actor,peer,scope,_)=crate::transport::close_diagnostic_tests::seeded_actor274(rid,epoch).await;
    actor.heartbeat_interval=Duration::from_secs(600);let native_started=actor.native_clock.as_ref().unwrap().sampled_at_for_test();
    let clock=actor.native_clock.as_ref().unwrap().observation(session.scope_nonce()).unwrap();let role=crate::login::gateway::Role {rid,server_id:"ns_300".into(),name:"Fixture".into(),level:80};
    let authority=Authority::selected_role274(&root.path().join("leases"),session,scope,clock,Constraints::role_day(),execution,guard,Purpose::Manual,role).await;
    Fixture {root,source,accounts,settings,authority,actor:Some(actor),peer:Some(peer),native_started}
}
fn gift_options(maximum:u32)->Value {json!({"use":true,"dry_run":false,"max_use":maximum,"sub_bid":17210,"sort_id":1})}
struct GiftRun {batch:Result<crate::tasks::Batch,String>,trace:GiftTrace,fixture:(tempfile::TempDir,PathBuf,PathBuf,Store)}
#[inline(never)]
fn public_gift(fixture:Fixture,world:GiftWorld,fault:Fault)->std::pin::Pin<Box<dyn std::future::Future<Output=GiftRun>>> {Box::pin(public_gift_inner(fixture,world,fault))}
async fn public_gift_inner(fixture:Fixture,mut world:GiftWorld,fault:Fault)->GiftRun {
    let Fixture {root,source,accounts,settings,authority,actor,peer,native_started}=fixture;
    let (service,execution,http)=authority.arena315_into_service().await;let mut peer=peer.unwrap();let rid=world.rid;
    let queued=async {
        assert!(service.run_tasks(vec!["usegift".into()],7,rid,"ns_300".into(),execution.reward_admission().clone()).await.is_err());
        let result=service.run_admitted_tasks(vec!["usegift".into()],7,rid,"ns_300".into(),execution).await;service.disconnect().await;result
    };
    let (batch,(),trace)=tokio::join!(queued,actor.unwrap().run(),gift_peer(&mut peer,&mut world,fault,native_started,&source));
    assert_eq!(http.completed().0,if batch.is_ok(){0}else{2});GiftRun {batch,trace,fixture:(root,source,accounts,settings)}
}
fn gift_rows(path:&Path)->Vec<Value> {
    if !path.exists() {return Vec::new();}
    let db=Connection::open_with_flags(path,rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();let present:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='usegift_attempts_v1')",[],|row|row.get(0)).unwrap();if !present{return vec![];}
    let mut statement=db.prepare("SELECT record_json FROM usegift_attempts_v1 ORDER BY rowid").unwrap();let rows=statement.query_map([],|row|row.get::<_,String>(0)).unwrap().map(|raw|serde_json::from_str(&raw.unwrap()).unwrap()).collect();rows
}

const LOCAL_GIFT_ACCOUNTS: [&str; 2] = ["usegift-local-primary", "usegift-local-alias"];

fn gift_workspace(root: &Path) -> (Store, AccountStore) {
    let settings = Store::new(root.join("settings.protected"));
    let saved = settings.create_local_workspace(None).unwrap();
    settings.save_task(saved.revision.as_deref(), "usegift", gift_options(2)).unwrap();
    let accounts = AccountStore::new(root.join("accounts.protected"));
    for name in LOCAL_GIFT_ACCOUNTS {
        let mut row = NewAccount::temporary(name.into(), "synthetic-password".into(), Channel::Gjx);
        row.binding = Some(Binding { rid: 7, server_id: "ns_300".into(), name: "Fixture".into() });
        accounts.add(accounts.snapshot().unwrap().revision.as_deref(), row).unwrap();
    }
    (settings, accounts)
}

fn local_gift_admission(root: &Path, settings: &Store) -> ExecutionAdmission {
    let revision = settings.snapshot().unwrap().revision;
    ExecutionAdmission::load(settings, revision.as_deref(), &root.join("free-rewards-v1.sqlite3")).unwrap()
}

#[inline(never)]
fn run_local_gift<'a>(
    root: &'a Path, accounts: &'a AccountStore, execution: ExecutionAdmission,
    account: &'a str, mut world: GiftWorld, fault: Fault,
) -> std::pin::Pin<Box<dyn std::future::Future<Output=(Result<crate::tasks::Batch, String>, GiftTrace)> + 'a>> {
    Box::pin(async move {
        let saved = accounts.snapshot().unwrap();
        let id = &saved.accounts.iter().find(|row| row.account == account).unwrap().id;
        let guard = accounts.select_batch(saved.revision.as_deref(), std::slice::from_ref(id))
            .unwrap().guard_for(id).unwrap().unwrap();
        let (session, mut actor, mut peer, scope, _) =
            crate::transport::close_diagnostic_tests::seeded_actor274(world.rid, world.now).await;
        actor.heartbeat_interval = Duration::from_secs(600);
        let native = actor.native_clock.as_ref().unwrap();
        let started = native.sampled_at_for_test();
        let clock = native.observation(session.scope_nonce()).unwrap();
        let rid = world.rid;
        let role = crate::login::gateway::Role { rid, server_id: "ns_300".into(), name: "Fixture".into(), level: 80 };
        let authority = Authority::selected_account274(&root.join("leases"), session, scope, clock,
            Constraints::role_day(), execution, guard, Purpose::Manual, role, account).await;
        let (service, execution, http) = authority.arena315_into_service().await;
        http.repeat_first_pending_for_fixture(2);
        let source = root.join("legacy");
        world.workspace_lock = Some(source.join("unattended.lock"));
        let actor = tokio::spawn(actor.run());
        let peer = tokio::spawn(async move { gift_peer(&mut peer, &mut world, fault, started, &source).await });
        let batch = service.run_prepared_tasks(vec!["usegift".into()], 7, rid, "ns_300".into(), execution).await;
        service.disconnect().await;
        actor.await.unwrap();
        (batch, peer.await.unwrap())
    })
}

#[tokio::test]
async fn usegift_native_workspace_confirms_zero_spend_and_lost_reply_never_replays_after_alias_restart() {
    for fault in [Fault::None, Fault::SecondUnknown] {
        let root = tempfile::tempdir().unwrap();
        let (settings, accounts) = gift_workspace(root.path());
        let settings_path = root.path().join("settings.protected");
        let account_path = root.path().join("accounts.protected");
        let settings_bytes = fs::read(&settings_path).unwrap();
        let account_bytes = fs::read(&account_path).unwrap();
        let source = root.path().join("legacy");
        let path = source.join("diamond_spending.sqlite3");
        let (batch, trace) = run_local_gift(root.path(), &accounts, local_gift_admission(root.path(), &settings),
            LOCAL_GIFT_ACCOUNTS[0], GiftWorld::new(7, 3, 17210), fault).await;
        let batch = batch.unwrap();
        let unknown = fault == Fault::SecondUnknown;
        let summary = &batch.results[0];
        assert_eq!(summary.kind, if unknown { Kind::Pending } else { Kind::Completed }, "{}", summary.detail);
        assert_eq!(summary.done, if unknown { 1 } else { 2 });
        assert_eq!(trace.uses.len(), 2, "the third token exceeds the saved limit");
        assert_eq!(batch.remaining, if unknown { vec!["usegift"] } else { vec![] });
        assert!(batch.history_error.is_none());
        let rows = gift_rows(&path);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0]["state"], "complete");
        assert_eq!(rows[1]["state"] == "complete", !unknown);
        let facts = &rows[0]["known"]["facts"];
        assert_eq!(facts["before"]["bag"]["items"]["945"]["quantity"], 3);
        assert_eq!(facts["after"]["bag"]["items"]["945"]["quantity"], 2);
        assert_eq!(facts["after"]["bag"]["items"]["946"]["quantity"], 3);
        assert_eq!(facts["before"]["assets"]["gold"], facts["after"]["assets"]["gold"]);
        assert_eq!(facts["before"]["assets"]["coin"], facts["after"]["assets"]["coin"]);
        let db = Connection::open_with_flags(&path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        assert_eq!(db.query_row::<u32, _, _>("SELECT COUNT(*) FROM entries", [], |row| row.get(0)).unwrap(), 0);
        drop(db);
        if unknown {
            let bytes = fs::read(&path).unwrap();
            let mut world = GiftWorld::new(7, 1, 17210);
            world.now = NOW + 86400;
            let (retry, trace) = run_local_gift(root.path(), &accounts, local_gift_admission(root.path(), &settings),
                LOCAL_GIFT_ACCOUNTS[1], world, Fault::None).await;
            let retry = retry.unwrap();
            assert_eq!(retry.results[0].kind, Kind::Pending);
            assert_eq!(retry.results[0].done, 0);
            assert!(trace.uses.is_empty());
            assert!(!trace.commands.contains(&10500));
            assert_eq!(fs::read(&path).unwrap(), bytes);
        }
        assert_eq!(fs::read(&settings_path).unwrap(), settings_bytes);
        assert_eq!(fs::read(&account_path).unwrap(), account_bytes);
        assert_eq!(fs::read(source.join("unattended.lock")).unwrap(), b"");
        assert!(!source.join("task_params.json").exists());
    }
}

#[tokio::test]
async fn usegift_native_workspace_refuses_missing_and_equal_byte_replaced_lock_without_recreation() {
    for replace in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let (settings, accounts) = gift_workspace(root.path());
        let admission = local_gift_admission(root.path(), &settings);
        let source = root.path().join("legacy");
        let lock = source.join("unattended.lock");
        let old = root.path().join("unattended.original.lock");
        fs::rename(&lock, &old).unwrap();
        if replace {
            fs::write(&lock, b"").unwrap();
        }
        let (batch, trace) = run_local_gift(root.path(), &accounts, admission,
            LOCAL_GIFT_ACCOUNTS[0], GiftWorld::new(7, 1, 17210), Fault::None).await;
        assert!(batch.is_err(), "{batch:?}");
        assert!(trace.commands.is_empty(), "{:?}", trace.commands);
        assert!(!source.join("diamond_spending.sqlite3").exists());
        assert_eq!(lock.exists(), replace);
        assert_eq!(fs::read(old).unwrap(), b"");
    }
}

#[tokio::test]
async fn usegift_public_preview_zero_false_empty_and_no_goods_keep_original_readonly_kinds() {
    for (options,quantity,expected) in [(json!({}),3,Kind::Skipped),(json!({"use":true}),3,Kind::Skipped),
        (json!({"use":false,"dry_run":false}),3,Kind::Queried),
        (json!({"use":true,"dry_run":false,"max_use":0}),3,Kind::Queried),
        (json!({"use":true,"dry_run":false,"bids":[]}),3,Kind::Queried),(gift_options(2),0,Kind::Queried)] {
        let fixture=gift_fixture(options,7).await;let path=fixture.source.join("diamond_spending.sqlite3");assert!(!path.exists());
        let run=public_gift(fixture,GiftWorld::new(7,quantity,17210),Fault::None).await;
        assert!(!path.exists(),"preview/zero/no-goods must not create the original journal");
        let batch=run.batch.unwrap();assert_eq!(batch.results[0].kind,expected);assert_eq!(batch.results[0].done,0);assert!(batch.remaining.is_empty());
        assert_eq!(run.trace.commands.iter().filter(|command|**command==10500).count(),1);assert!(!run.trace.commands.contains(&10300));assert!(run.trace.uses.is_empty());assert!(gift_rows(&run.fixture.1.join("diamond_spending.sqlite3")).is_empty());
    }
}
#[tokio::test]
async fn usegift_public_three_same_instance_uses_and_second_group_confirm_exact_resources_without_diamond_debits() {
    for (reward,group) in [(17210,1),(17211,2)] {
        let mut options=gift_options(3);options["sub_bid"]=json!(reward);options["sort_id"]=json!(group);options["future"]=json!({"retain":true});
        let fixture=gift_fixture(options.clone(),7).await;let protected=fs::read(fixture.root.path().join("settings.protected")).unwrap();let source=fs::read(fixture.source.join("task_params.json")).unwrap();
        let run=public_gift(fixture,GiftWorld::new(7,3,reward),Fault::None).await;let batch=run.batch.unwrap();
        assert_eq!(batch.results[0].kind,Kind::Completed);assert_eq!(batch.results[0].done,3);assert_eq!(run.trace.uses.len(),3);assert!(batch.remaining.is_empty());assert!(batch.history_error.is_none());
        let rows=gift_rows(&run.fixture.1.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),3);
        for row in rows {assert_eq!(row["state"],"complete");assert_eq!(row["before"]["options"],options);assert_eq!(row["before"]["plan"]["instance"],945);}
        let db=Connection::open(run.fixture.1.join("diamond_spending.sqlite3")).unwrap();assert_eq!(db.query_row::<u32,_,_>("SELECT COUNT(*) FROM entries",[],|row|row.get(0)).unwrap(),0);
        assert_eq!(fs::read(run.fixture.0.path().join("settings.protected")).unwrap(),protected);assert_eq!(fs::read(run.fixture.1.join("task_params.json")).unwrap(),source);
    }
}
#[tokio::test]
async fn usegift_native_duplicate_partial_malformed_late_and_stale_bag_refuse_before_use() {
    for fault in [Fault::DuplicateBase,Fault::DuplicateSupplement,Fault::ConflictSupplement,Fault::Partial,Fault::Malformed,Fault::LateBag,Fault::ChangedFresh] {
        let run=public_gift(gift_fixture(gift_options(3),7).await,GiftWorld::new(7,3,17210),fault).await;
        let batch=run.batch.unwrap();assert_eq!(batch.results[0].kind,Kind::Failed,"{fault:?}");assert_eq!(batch.results[0].done,0);assert!(run.trace.uses.is_empty(),"{fault:?}");assert!(gift_rows(&run.fixture.1.join("diamond_spending.sqlite3")).is_empty());
    }
}
#[tokio::test]
async fn usegift_native_ack_alone_missing_decrement_rewards_metadata_money_level_or_day_stay_unknown_without_replay() {
    for fault in [Fault::MissingAck,Fault::WrongAck,Fault::GiftMissing,Fault::RewardMissing,Fault::Unrelated,Fault::Gold,Fault::Coin,Fault::Level,Fault::CrossDay,Fault::DuplicateAck,Fault::AfterAckSource] {
        let run=public_gift(gift_fixture(gift_options(3),7).await,GiftWorld::new(7,3,17210),fault).await;
        let batch=run.batch.unwrap();assert_eq!(batch.results[0].kind,Kind::Pending,"{fault:?}");assert_eq!(batch.results[0].done,0);assert_eq!(run.trace.uses.len(),1);assert_eq!(batch.remaining,vec!["usegift"]);
        let rows=gift_rows(&run.fixture.1.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),1);assert_ne!(rows[0]["state"],"complete");
    }
}
#[tokio::test]
async fn usegift_native_confirmed_prefix_survives_second_unknown_and_same_role_alias_or_new_day_cannot_replay() {
    let run=public_gift(gift_fixture(gift_options(3),7).await,GiftWorld::new(7,3,17210),Fault::SecondUnknown).await;
    let batch=run.batch.unwrap();assert_eq!(batch.results[0].kind,Kind::Pending);assert_eq!(batch.results[0].done,1);assert_eq!(run.trace.uses.len(),2);
    let rows=gift_rows(&run.fixture.1.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),2);assert_eq!(rows[0]["state"],"complete");assert_ne!(rows[1]["state"],"complete");
    let identity=crate::spending::identity("another-channel-account","obug",7,"ns_300").unwrap();let journal=crate::economic::Journal::for_role(&run.fixture.1.join("diamond_spending.sqlite3"),&identity,7,"ns_300").unwrap();assert!(journal.usegift_pending().unwrap());
    assert_eq!(journal.check_admission(crate::economic::Domain::Donation),Err(crate::economic::Error::Pending));
    let identity=crate::spending::identity("recruit71","gjx",9,"ns_300").unwrap();let other=crate::economic::Journal::for_role(&run.fixture.1.join("diamond_spending.sqlite3"),&identity,9,"ns_300").unwrap();assert!(!other.usegift_pending().unwrap());
    assert!(other.check_admission(crate::economic::Domain::Donation).is_ok());
    let (root,source,accounts,settings)=run.fixture;
    let retry=public_gift(Fixture::bind(root,source,accounts,settings,Purpose::Manual).await,GiftWorld::new(7,2,17210),Fault::None).await;
    let batch=retry.batch.unwrap();assert_eq!(batch.results[0].kind,Kind::Pending);assert!(retry.trace.uses.is_empty());assert_eq!(gift_rows(&retry.fixture.1.join("diamond_spending.sqlite3")),rows);
}
#[tokio::test]
async fn usegift_native_real_sql_wait_preserves_source_physical_identity_and_cancel_boundary() {
    for cancel in [false,true] {
        let fixture=gift_fixture(gift_options(1),7).await;let source=fixture.source.clone();
        let path=source.join("diamond_spending.sqlite3");let (done,ended)=std::sync::mpsc::channel();
        crate::transport::usegift_native::set_test_hook("wire-sql",Box::new(move|token| {
            let db=Connection::open(&path).unwrap();db.execute_batch("BEGIN EXCLUSIVE").unwrap();
            std::thread::spawn(move|| {std::thread::sleep(Duration::from_millis(120));
                if cancel {token.cancel();}else{equal_replace(&source.join("task_params.json"));}
                db.execute_batch("ROLLBACK").unwrap();done.send(()).unwrap();});
        }));
        let run=public_gift(fixture,GiftWorld::new(7,1,17210),Fault::None).await;ended.recv_timeout(Duration::from_secs(5)).unwrap();
        let batch=run.batch.unwrap();assert_eq!(batch.results[0].done,0);assert!(matches!(batch.results[0].kind,Kind::Pending|Kind::Failed));assert!(run.trace.uses.is_empty());
        let rows=gift_rows(&run.fixture.1.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),1);assert_ne!(rows[0]["state"],"complete");
    }
}

#[tokio::test]
async fn usegift_native_wrong_or_unavailable_group_and_original_level_refuse_before_reservation() {
    for (sub,group,level) in [(0,1,80),(17211,1,80),(17210,2,80),(10004,1,80),(17210,0,80),(17210,1,1000)] {
        let mut options=gift_options(1);options["sub_bid"]=json!(sub);options["sort_id"]=json!(group);
        let mut world=GiftWorld::new(7,2,17210);world.wallet["lev"]=json!(level);
        let run=public_gift(gift_fixture(options,7).await,world,Fault::None).await;let batch=run.batch.unwrap();
        assert_eq!(batch.results[0].kind,Kind::Failed);assert!(run.trace.uses.is_empty());assert!(gift_rows(&run.fixture.1.join("diamond_spending.sqlite3")).is_empty());
    }
}

#[tokio::test]
async fn usegift_public_invalid_saved_bids_and_numeric_switches_refuse_before_any_native_read() {
    for options in [json!({"use":1}),json!({"dry_run":"false"}),json!({"max_use":true}),json!({"sub_bid":true}),json!({"sort_id":true}),
        json!({"bids":[39158,39158]}),json!({"bids":[true]}),json!({"bids":[39159]})] {
        let run=public_gift(gift_fixture(options,7).await,GiftWorld::new(7,2,17210),Fault::None).await;
        assert!(run.batch.is_err());assert!(run.trace.commands.is_empty());assert!(run.trace.uses.is_empty());
    }
}

#[tokio::test]
async fn usegift_native_unrelated_role_settles_on_the_exact_database_with_original_unknown_role_unchanged() {
    let blocked=public_gift(gift_fixture(gift_options(3),7).await,GiftWorld::new(7,3,17210),Fault::MissingAck).await;
    assert_eq!(blocked.batch.unwrap().results[0].kind,Kind::Pending);let path=blocked.fixture.1.join("diamond_spending.sqlite3");let old=gift_rows(&path);assert_eq!(old.len(),1);
    let fixture=Box::pin(gift_fixture_source(gift_options(3),9,Some(blocked.fixture.1.clone()),NOW)).await;
    let settled=public_gift(fixture,GiftWorld::new(9,3,17210),Fault::None).await;let batch=settled.batch.unwrap();assert_eq!(batch.results[0].kind,Kind::Completed);assert_eq!(batch.results[0].done,3);
    let rows=gift_rows(&path);assert_eq!(rows.len(),4);assert_eq!(rows[0],old[0]);assert!(rows[1..].iter().all(|row|row["state"]=="complete"));
}

#[tokio::test]
async fn usegift_native_actual_new_day_session_keeps_previous_unknown_fence_without_query_or_replay() {
    let blocked=public_gift(gift_fixture(gift_options(1),7).await,GiftWorld::new(7,1,17210),Fault::MissingAck).await;
    assert_eq!(blocked.batch.unwrap().results[0].kind,Kind::Pending);let rows=gift_rows(&blocked.fixture.1.join("diamond_spending.sqlite3"));
    let next=NOW+86400;let fixture=Box::pin(gift_fixture_source(gift_options(1),7,Some(blocked.fixture.1.clone()),next)).await;
    let mut world=GiftWorld::new(7,1,17210);world.now=next;let run=public_gift(fixture,world,Fault::None).await;
    assert_eq!(run.batch.unwrap().results[0].kind,Kind::Pending);assert!(run.trace.uses.is_empty());assert!(!run.trace.commands.contains(&10500));assert_eq!(gift_rows(&blocked.fixture.1.join("diamond_spending.sqlite3")),rows);
}

#[tokio::test]
async fn usegift_native_all_rewards_in_one_selected_group_are_sent_and_independently_delivered_each_use() {
    struct Reset;impl Drop for Reset {fn drop(&mut self){crate::usegift::set_test_rules(None);}}
    let _reset=Reset;let mut rules:Value=serde_json::from_str(include_str!("../../../../data/usegift-rules.json")).unwrap();rules["gifts"]["39158"]["choices"][1]["sort_id"]=json!(1);crate::usegift::set_test_rules(Some(rules));
    let mut world=GiftWorld::new(7,2,17210);world.also_reward=Some(17211);
    let run=public_gift(gift_fixture(gift_options(2),7).await,world,Fault::None).await;let batch=run.batch.unwrap();assert_eq!(batch.results[0].kind,Kind::Completed);assert_eq!(batch.results[0].done,2);
    assert_eq!(batch.results[0].evidence[0]["rewards"],json!({"17210":2,"17211":2}));assert_eq!(run.trace.uses.len(),2);assert!(run.trace.uses.iter().all(|values|values["args"].as_array().unwrap().len()==3));
}

#[tokio::test]
async fn usegift_native_exhausts_sorted_instances_and_keeps_zero_rows_without_limiting_uses_to_stack_count() {
    let mut world=GiftWorld::new(7,1,17210);world.items.push(gift_item(949,39158,2,4));
    let run=public_gift(gift_fixture(gift_options(10),7).await,world,Fault::None).await;let batch=run.batch.unwrap();assert_eq!(batch.results[0].kind,Kind::Completed);assert_eq!(batch.results[0].done,3);
    assert_eq!(run.trace.uses.iter().map(|values|values["id"].as_u64().unwrap()).collect::<Vec<_>>(),vec![945,949,949]);
    assert_eq!(gift_rows(&run.fixture.1.join("diamond_spending.sqlite3")).len(),3);
}

#[tokio::test]
async fn usegift_native_dropping_actual_public_future_after_tcp_ack_keeps_durable_unknown_and_stops_postreads() {
    let Fixture {root:_root,source,accounts:_,settings:_,authority,actor,peer,native_started}=gift_fixture(gift_options(2),7).await;
    let (service,execution,_http)=authority.arena315_into_service().await;let signal=Arc::new(tokio::sync::Notify::new());let mut world=GiftWorld::new(7,2,17210);world.abandon=Some(signal.clone());let mut peer=peer.unwrap();
    let queued=async {
        let mut future=Box::pin(service.run_admitted_tasks(vec!["usegift".into()],7,7,"ns_300".into(),execution));
        tokio::select! {biased;
            _=signal.notified()=>{},
            _result=&mut future=>panic!("original receiver unexpectedly completed"),
        }
        drop(future);service.disconnect().await;
    };
    let ((),(),trace)=tokio::join!(queued,actor.unwrap().run(),gift_peer(&mut peer,&mut world,Fault::None,native_started,&source));
    assert_eq!(trace.uses.len(),1);let rows=gift_rows(&source.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),1);assert_ne!(rows[0]["state"],"complete");
}

#[tokio::test]
async fn usegift_public_batch_controller_uses_the_same_native_producer_and_keeps_terminal_receipts() {
    let Fixture {root:_root,source,accounts,settings:_,authority,actor,peer,native_started}=gift_fixture(gift_options(2),7).await;
    let accounts=AccountStore::new(accounts);let all=accounts.snapshot().unwrap();let selection=accounts.select_batch(all.revision.as_deref(),&[all.accounts[0].id.clone()]).unwrap();
    let (service,admission,http)=authority.recruit180_into_service();http.repeat_first_pending_for_fixture(1);let controller=crate::batch::Controller::connected_recruit180_fixture(service);
    let id=controller.start(crate::batch::Request {accounts:selection,mode:crate::batch::Mode::Tasks,concurrency:1,keys:vec!["usegift".into()],admission}).unwrap();
    let mut peer=peer.unwrap();let mut world=GiftWorld::new(7,2,17210);
    let monitor=async {tokio::time::timeout(Duration::from_secs(90),async {loop {if !controller.snapshot().await.active {break;}tokio::time::sleep(Duration::from_millis(20)).await;}}).await.unwrap();controller.disconnect_all(&id).await.unwrap();};
    let ((),(),trace)=tokio::join!(monitor,actor.unwrap().run(),gift_peer(&mut peer,&mut world,Fault::None,native_started,&source));
    let state=controller.snapshot().await;assert_eq!(state.rows.len(),1);assert_eq!(state.rows[0].status,crate::batch::Status::Completed);assert!(state.rows[0].remaining.is_empty());assert_eq!(state.rows[0].results[0].done,2);assert_eq!(trace.uses.len(),2);assert_eq!(gift_rows(&source.join("diamond_spending.sqlite3")).len(),2);assert_eq!(http.completed().0,0);
}

#[tokio::test]
async fn usegift_actual_unknown_in_external_imported_source_blocks_native_update_rollback_and_source_switch() {
    let run=public_gift(gift_fixture(gift_options(1),7).await,GiftWorld::new(7,1,17210),Fault::MissingAck).await;
    assert_eq!(run.batch.unwrap().results[0].kind,Kind::Pending);
    let target_dir=tempfile::tempdir().unwrap();let target=target_dir.path().join("NvshenDaily.exe");fs::write(&target,b"original-executable").unwrap();
    let protected=run.fixture.0.path().join("settings.protected");let raw=fs::read(&protected).unwrap();let rows=gift_rows(&run.fixture.1.join("diamond_spending.sqlite3"));
    assert!(crate::economic::usegift::deployment_guard_for(&target,&protected).is_err());
    let another=run.fixture.0.path().join("another");fs::create_dir(&another).unwrap();fs::write(another.join("task_params.json"),b"{\"usegift\":{}}").unwrap();
    let snapshot=run.fixture.3.snapshot().unwrap();assert!(run.fixture.3.import_folder(snapshot.revision.as_deref(),&another).is_err());
    assert_eq!(fs::read(&target).unwrap(),b"original-executable");assert_eq!(fs::read(&protected).unwrap(),raw);assert_eq!(gift_rows(&run.fixture.1.join("diamond_spending.sqlite3")),rows);
}

#[tokio::test]
async fn usegift_actual_complete_rows_allow_replacement_but_hold_exact_source_against_new_wire_or_sql_until_release() {
    let run=public_gift(gift_fixture(gift_options(1),7).await,GiftWorld::new(7,1,17210),Fault::None).await;
    assert_eq!(run.batch.unwrap().results[0].kind,Kind::Completed);let path=run.fixture.1.join("diamond_spending.sqlite3");let original=fs::read(&path).unwrap();
    let target_dir=tempfile::tempdir().unwrap();let target=target_dir.path().join("NvshenDaily.exe");fs::write(&target,b"old-exe").unwrap();
    let protected=run.fixture.0.path().join("settings.protected");
    fs::write(run.fixture.1.join("unattended.lock"),b"preserved-old-lock-owner").unwrap();
    let revision=run.fixture.3.snapshot().unwrap().revision;
    let source=run.fixture.1.canonicalize().unwrap();
    let origin=crate::settings::usegift::Original::capture(&run.fixture.3,revision.as_deref(),Some(&source)).unwrap();
    let guard=crate::economic::usegift::deployment_guard_for(&target,&protected).unwrap();guard.check().unwrap();
    let identity=crate::spending::identity("recruit71","gjx",7,"ns_300").unwrap();
    assert!(crate::legacy_admission::usegift::UseGiftGuard::capture(&origin,&identity).is_err());
    let db=Connection::open(&path).unwrap();assert!(db.execute_batch("BEGIN IMMEDIATE").is_err());drop(db);guard.check().unwrap();drop(guard);
    assert_eq!(fs::read(&path).unwrap(),original);
    let db=Connection::open(&path).unwrap();let raw:String=db.query_row("SELECT record_json FROM usegift_attempts_v1",[],|row|row.get(0)).unwrap();assert_eq!(raw.matches("\"used\":1").count(),1);let changed=raw.replace("\"used\":1","\"used\":2");db.execute("UPDATE usegift_attempts_v1 SET record_json=?",[changed]).unwrap();drop(db);
    assert!(crate::economic::usegift::deployment_guard_for(&target,&protected).is_err());assert_eq!(fs::read(target).unwrap(),b"old-exe");
}

#[tokio::test]
async fn usegift_actual_reserved_commit_then_cancel_keeps_original_no_wire_row_terminal_not_sent() {
    let fired=Arc::new(std::sync::atomic::AtomicBool::new(false));let observed=fired.clone();
    crate::transport::usegift_native::set_test_hook("before-journal-create",Box::new(move|cancel| {
        crate::transport::usegift_native::set_commit_fixture("reserved",Box::new(move|| {observed.store(true,std::sync::atomic::Ordering::SeqCst);cancel.cancel();}));
    }));
    let run=public_gift(gift_fixture(gift_options(2),7).await,GiftWorld::new(7,2,17210),Fault::None).await;
    assert!(fired.load(std::sync::atomic::Ordering::SeqCst));let result=&run.batch.unwrap().results[0];
    assert_eq!(result.kind,Kind::Failed);assert_eq!(result.done,0);assert!(run.trace.uses.is_empty());
    let rows=gift_rows(&run.fixture.1.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),1);
    assert_eq!(rows[0]["state"],"not_sent");assert!(rows[0]["wire"].is_null());assert!(rows[0]["ack"].is_null());assert!(rows[0]["known"].is_null());
}
#[tokio::test]
async fn usegift_actual_complete_commit_then_cancel_preserves_one_confirmed_prefix_without_pending_or_second_use() {
    let fired=Arc::new(std::sync::atomic::AtomicBool::new(false));let observed=fired.clone();
    crate::transport::usegift_native::set_test_hook("before-journal-create",Box::new(move|cancel| {
        crate::transport::usegift_native::set_commit_fixture("complete",Box::new(move|| {observed.store(true,std::sync::atomic::Ordering::SeqCst);cancel.cancel();}));
    }));
    let run=public_gift(gift_fixture(gift_options(2),7).await,GiftWorld::new(7,2,17210),Fault::None).await;
    assert!(fired.load(std::sync::atomic::Ordering::SeqCst));let result=&run.batch.unwrap().results[0];
    assert_eq!(result.kind,Kind::Failed);assert_eq!(result.done,1);assert_eq!(run.trace.uses.len(),1);
    let rows=gift_rows(&run.fixture.1.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),1);
    assert_eq!(rows[0]["state"],"complete");assert_eq!(rows[0]["known"]["facts"]["used"],1);
    assert_eq!(result.evidence[0]["pending"],false);
}
#[tokio::test]
async fn usegift_late_foreign_journal_after_original_absence_is_not_adopted_or_rewritten() {
    let fixture=gift_fixture(gift_options(1),7).await;let path=fixture.source.join("diamond_spending.sqlite3");assert!(!path.exists());
    let owned=path.clone();let expected=Arc::new(Mutex::new(None));let bytes=expected.clone();
    crate::transport::usegift_native::set_test_hook("before-journal-create",Box::new(move|_| {
        let db=Connection::open(&owned).unwrap();db.execute_batch("CREATE TABLE foreign_original (value TEXT); INSERT INTO foreign_original VALUES ('keep late original');").unwrap();drop(db);
        *bytes.lock().unwrap()=Some(fs::read(&owned).unwrap());
    }));
    let run=public_gift(fixture,GiftWorld::new(7,1,17210),Fault::None).await;
    assert!(run.trace.uses.is_empty());assert_eq!(run.batch.unwrap().results[0].kind,Kind::Pending);
    assert_eq!(fs::read(&path).unwrap(),expected.lock().unwrap().as_ref().unwrap().as_slice());
    let db=Connection::open_with_flags(path,rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    assert_eq!(db.query_row::<String,_,_>("SELECT value FROM foreign_original",[],|row|row.get(0)).unwrap(),"keep late original");
    assert_eq!(db.query_row::<u32,_,_>("SELECT COUNT(*) FROM sqlite_master WHERE name='usegift_attempts_v1'",[],|row|row.get(0)).unwrap(),0);
}

#[tokio::test]
async fn usegift_late_native_gold_coin_or_reward_delta_after_full_snapshot_never_commits_or_sends_twice() {
    for fault in [Fault::LateGoldDelta,Fault::LateCoinDelta,Fault::LateRewardRevert] {
        let run=public_gift(gift_fixture(gift_options(2),7).await,GiftWorld::new(7,2,17210),fault).await;
        let batch=run.batch.unwrap();let result=&batch.results[0];
        assert_eq!(result.kind,Kind::Pending,"{fault:?}");assert_eq!(result.done,0);assert_eq!(run.trace.uses.len(),1);
        let rows=gift_rows(&run.fixture.1.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),1);assert_ne!(rows[0]["state"],"complete");
    }
}
#[tokio::test]
async fn usegift_own_delivery_pushes_followed_by_full_native_reread_keep_two_round_exact_confirmation() {
    let run=public_gift(gift_fixture(gift_options(2),7).await,GiftWorld::new(7,2,17210),Fault::OwnPush).await;
    let batch=run.batch.unwrap();assert_eq!(batch.results[0].kind,Kind::Completed);assert_eq!(batch.results[0].done,2);assert_eq!(run.trace.uses.len(),2);
    assert_eq!(gift_rows(&run.fixture.1.join("diamond_spending.sqlite3")).iter().filter(|row|row["state"]=="complete").count(),2);
}
#[tokio::test]
async fn usegift_actual_asset_delta_during_wire_sql_wait_invalidates_original_before_without_mutation_bytes() {
    let Fixture {root:_root,source,accounts:_,settings:_,authority,actor,peer,native_started}=gift_fixture(gift_options(2),7).await;
    let std_peer=peer.unwrap().into_std().unwrap();let mut push=std_peer.try_clone().unwrap();let mut peer=TcpStream::from_std(std_peer).unwrap();
    let path=source.join("diamond_spending.sqlite3");let (completed,ended)=std::sync::mpsc::channel();
    crate::transport::usegift_native::set_test_hook("wire-sql",Box::new(move |_| {
        let db=Connection::open(path).unwrap();db.execute_batch("BEGIN EXCLUSIVE").unwrap();
        std::thread::spawn(move|| {std::thread::sleep(Duration::from_millis(120));
            std::io::Write::write_all(&mut push,&frame(10305,json!({"assets":[{"label":3,"val":9999}]}))).unwrap();
            db.execute_batch("ROLLBACK").unwrap();completed.send(()).unwrap();});
    }));
    let (service,execution,_http)=authority.arena315_into_service().await;let mut world=GiftWorld::new(7,2,17210);
    let queued=async {let batch=service.run_admitted_tasks(vec!["usegift".into()],7,7,"ns_300".into(),execution).await;service.disconnect().await;batch.unwrap()};
    let (batch,(),trace)=tokio::join!(queued,actor.unwrap().run(),gift_peer(&mut peer,&mut world,Fault::None,native_started,&source));
    ended.recv_timeout(Duration::from_secs(5)).unwrap();assert_eq!(batch.results[0].done,0);assert_eq!(batch.results[0].kind,Kind::Pending);assert!(trace.uses.is_empty());
    let rows=gift_rows(&source.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),1);assert_ne!(rows[0]["state"],"complete");
}
fn copy_real_boss_rows(source:&Path,destination:&Path) {
    let old=Connection::open_with_flags(source,rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let sql:String=old.query_row("SELECT sql FROM sqlite_master WHERE name='guildboss_attempts_v1'",[],|row|row.get(0)).unwrap();
    let mut statement=old.prepare("SELECT id,identity,role_key,record_json FROM guildboss_attempts_v1 ORDER BY rowid").unwrap();
    let rows=statement.query_map([],|row|Ok((row.get::<_,String>(0)?,row.get::<_,String>(1)?,row.get::<_,String>(2)?,row.get::<_,String>(3)?))).unwrap().collect::<Result<Vec<_>,_>>().unwrap();
    let db=Connection::open(destination).unwrap();db.execute_batch(&sql).unwrap();
    for row in rows {db.execute("INSERT INTO guildboss_attempts_v1 VALUES (?,?,?,?)",rusqlite::params![row.0,row.1,row.2,row.3]).unwrap();}
}
#[tokio::test]
async fn usegift_combo_real_boss_and_gift_share_single_update_lock_and_each_pending_blocks_actual_store_guard() {
    for (boss_pending,gift_pending) in [(false,false),(true,false),(false,true)] {
        let boss=Box::pin(crate::transport::recruit_native_read::action::guildboss_native_journal_fixture(boss_pending)).await;
        let run=public_gift(gift_fixture(gift_options(1),7).await,GiftWorld::new(7,1,17210),if gift_pending{Fault::MissingAck}else{Fault::None}).await;
        assert_eq!(run.batch.unwrap().results[0].kind,if gift_pending{Kind::Pending}else{Kind::Completed});
        let path=run.fixture.1.join("diamond_spending.sqlite3");copy_real_boss_rows(&boss.path().join("legacy/diamond_spending.sqlite3"),&path);
        let before=fs::read(&path).unwrap();let store=Store::new(run.fixture.0.path().join("settings.protected"));
        let guard=store.guildboss_replacement_guard();
        if boss_pending||gift_pending {assert!(guard.is_err());}
        else {let guard=guard.unwrap();guard.recheck().unwrap();let second=Connection::open(&path).unwrap();second.busy_timeout(Duration::ZERO).unwrap();assert!(second.execute_batch("BEGIN IMMEDIATE").is_err());drop(second);guard.recheck().unwrap();drop(guard);}
        assert_eq!(fs::read(&path).unwrap(),before);
    }
}

pub(crate) async fn native_gift_journal_directory(pending:bool)->tempfile::TempDir {
    let run=public_gift(gift_fixture(gift_options(1),7).await,GiftWorld::new(7,1,17210),if pending{Fault::MissingAck}else{Fault::None}).await;
    assert_eq!(run.batch.unwrap().results[0].kind,if pending{Kind::Pending}else{Kind::Completed});
    let (root,_source,_accounts,_settings)=run.fixture;root
}

// Public catalog is the sole task permission; these cases never enter GiftEntry.
fn public_gift44_catalog() {
    assert!(crate::tasks::ENABLED.contains(&"usegift"));
    assert!(crate::tasks::ENABLED.contains(&"recruit"));
    assert!(crate::tasks::ENABLED.contains(&"guildboss"));
    assert!(crate::tasks::ENABLED.contains(&"sweep"));
    assert!(crate::plan(&["usegift".into()]).unwrap().runnable);
    assert!(!crate::tasks::recruit_entry180_fixture::admitted(&["usegift".into()]));
}

#[inline(never)]
fn gift_default_store44()->std::pin::Pin<Box<dyn std::future::Future<Output=Fixture>>> {
    Box::pin(gift_default_store44_inner())
}
async fn gift_default_store44_inner()->Fixture {
    let root=tempfile::tempdir().unwrap();let source=root.path().to_owned();
    let settings=Store::new(root.path().join("settings.protected"));
    assert!(settings.snapshot().unwrap().revision.is_none());assert!(settings.legacy_source().unwrap().is_none());
    let directory=root.path().join("accounts");fs::create_dir(&directory).unwrap();
    let accounts=directory.join("accounts.protected");let account_store=AccountStore::new(accounts.clone());
    let mut account=NewAccount::temporary("recruit71".into(),"synthetic-password".into(),Channel::Gjx);
    account.binding=Some(Binding {rid:7,server_id:"ns_300".into(),name:"Fixture".into()});
    let saved=account_store.add(None,account).unwrap();let id=saved.accounts[0].id.clone();
    let selected=account_store.select_batch(saved.revision.as_deref(),&[id.clone()]).unwrap();
    let guard=selected.guard_for(&id).unwrap().unwrap();
    let execution=ExecutionAdmission::load(&settings,None,&root.path().join("free-rewards-v1.sqlite3")).unwrap();
    let (session,mut actor,peer,scope,_)=crate::transport::close_diagnostic_tests::seeded_actor274(7,NOW).await;
    actor.heartbeat_interval=Duration::from_secs(600);let native_started=actor.native_clock.as_ref().unwrap().sampled_at_for_test();
    let clock=actor.native_clock.as_ref().unwrap().observation(session.scope_nonce()).unwrap();
    let role=crate::login::gateway::Role {rid:7,server_id:"ns_300".into(),name:"Fixture".into(),level:80};
    let authority=Authority::selected_role274(&root.path().join("leases"),session,scope,clock,Constraints::role_day(),execution,guard,Purpose::Manual,role).await;
    Fixture {root,source,accounts,settings,authority,actor:Some(actor),peer:Some(peer),native_started}
}

struct PublicGiftBatch44 {
    state:crate::batch::Snapshot,trace:GiftTrace,
    fixture:(tempfile::TempDir,PathBuf,PathBuf,Store),
}
#[inline(never)]
fn normal_gift_batch44(fixture:Fixture,world:GiftWorld,fault:Fault)
    ->std::pin::Pin<Box<dyn std::future::Future<Output=PublicGiftBatch44>>> {
    Box::pin(normal_gift_batch44_inner(fixture,world,fault))
}
async fn normal_gift_batch44_inner(fixture:Fixture,mut world:GiftWorld,fault:Fault)->PublicGiftBatch44 {
    public_gift44_catalog();
    let Fixture {root,source,accounts,settings,authority,actor,peer,native_started}=fixture;
    let account_store=AccountStore::new(accounts.clone());let saved=account_store.snapshot().unwrap();
    let selection=account_store.select_batch(saved.revision.as_deref(),&[saved.accounts[0].id.clone()]).unwrap();
    let selected_id=saved.accounts[0].id.clone();
    let (service,admission,http)=authority.recruit180_into_service();http.repeat_first_pending_for_fixture(1);
    let controller=crate::batch::Controller::connected_recruit180_fixture(service);
    let id=controller.start(crate::batch::Request {accounts:selection,mode:crate::batch::Mode::Tasks,
        concurrency:1,keys:vec!["usegift".into()],admission}).unwrap();
    let mut peer=peer.unwrap();
    let monitor=async {
        tokio::time::timeout(Duration::from_secs(90),async {
            loop {if !controller.snapshot().await.active {break;}tokio::time::sleep(Duration::from_millis(20)).await;}
        }).await.unwrap();controller.disconnect_all(&id).await.unwrap();
    };
    let ((),(),trace)=tokio::join!(monitor,actor.unwrap().run(),gift_peer(&mut peer,&mut world,fault,native_started,&source));
    let state=controller.snapshot().await;
    assert_eq!(state.rows.len(),1);assert_eq!(state.rows[0].id,selected_id);
    assert_eq!(state.rows[0].account,"recruit71");assert_eq!(state.rows[0].channel,Channel::Gjx);
    assert_eq!(state.rows[0].role.rid,world.rid);assert_eq!(state.rows[0].role.server_id,"ns_300");
    assert_eq!(state.keys,vec!["usegift"]);assert_eq!(http.completed().0,0);
    PublicGiftBatch44 {state,trace,fixture:(root,source,accounts,settings)}
}

#[tokio::test]
async fn usegift_public44_normal_saved_service_default_and_explicit_zero_keep_settings_and_journal_readonly() {
    public_gift44_catalog();
    let fixture=gift_default_store44().await;let path=fixture.source.join("diamond_spending.sqlite3");
    let protected=fixture.root.path().join("settings.protected");assert!(!path.exists());assert!(!protected.exists());
    let run=public_gift(fixture,GiftWorld::new(7,2,17210),Fault::None).await;
    let batch=run.batch.unwrap();assert_eq!(batch.role.rid,7);assert_eq!(batch.results[0].kind,Kind::Skipped);
    assert_eq!(batch.results[0].done,0);assert!(batch.remaining.is_empty());assert!(run.trace.uses.is_empty());
    assert!(!path.exists());assert!(!protected.exists());assert!(run.fixture.3.legacy_source().unwrap().is_none());
    for options in [json!({"use":false,"dry_run":false,"max_use":0,"sub_bid":0,"sort_id":0,"bids":[],"future":{"keep":true}}),
        json!({"use":true,"dry_run":false,"max_use":0,"bids":[],"future":{"keep":true}})] {
        let fixture=gift_fixture(options.clone(),7).await;
        let protected=fs::read(fixture.root.path().join("settings.protected")).unwrap();
        let config=fs::read(fixture.source.join("task_params.json")).unwrap();let accounts=fs::read(&fixture.accounts).unwrap();
        let run=public_gift(fixture,GiftWorld::new(7,2,17210),Fault::None).await;
        let batch=run.batch.unwrap();assert_eq!(batch.results[0].kind,Kind::Queried);assert_eq!(batch.results[0].done,0);
        assert!(run.trace.uses.is_empty());assert!(!run.fixture.1.join("diamond_spending.sqlite3").exists());
        let snapshot=run.fixture.3.snapshot().unwrap();
        for field in ["use","dry_run","max_use"] {assert_eq!(snapshot.params["usegift"][field],options[field]);}
        let canonical=run.fixture.1.canonicalize().unwrap();
        let original=crate::settings::usegift::Original::capture(&run.fixture.3,snapshot.revision.as_deref(),Some(&canonical)).unwrap();
        assert_eq!(original.options(),&options);
        assert_eq!(fs::read(run.fixture.0.path().join("settings.protected")).unwrap(),protected);
        assert_eq!(fs::read(run.fixture.1.join("task_params.json")).unwrap(),config);assert_eq!(fs::read(&run.fixture.2).unwrap(),accounts);
    }
}

#[tokio::test]
async fn usegift_public44_normal_selected_batch_confirms_one_explicit_group_with_full_native_delivery_and_no_debit() {
    let options=json!({"use":true,"dry_run":false,"max_use":1,"sub_bid":17211,"sort_id":2,"bids":[39158],"future":{"keep":true}});
    let fixture=gift_fixture(options.clone(),7).await;
    let protected=fs::read(fixture.root.path().join("settings.protected")).unwrap();let config=fs::read(fixture.source.join("task_params.json")).unwrap();
    let run=normal_gift_batch44(fixture,GiftWorld::new(7,1,17211),Fault::None).await;
    let row=&run.state.rows[0];assert_eq!(row.status,crate::batch::Status::Completed);
    assert!(row.remaining.is_empty());assert!(row.history_error.is_none());assert_eq!(row.results[0].task,"usegift");
    assert_eq!(row.results[0].kind,Kind::Completed);assert_eq!(row.results[0].done,1);assert_eq!(run.trace.uses.len(),1);
    assert_eq!(run.trace.uses[0],json!({"id":945,"quantity":1,"args":[{"name":1,"value":17211,"str":""},{"name":2,"value":2,"str":""}]}));
    let path=run.fixture.1.join("diamond_spending.sqlite3");let rows=gift_rows(&path);assert_eq!(rows.len(),1);
    let record=&rows[0];assert_eq!(record["state"],"complete");assert_eq!(record["before"]["options"],options);
    assert_eq!(record["known"]["facts"]["used"],1);assert_eq!(record["known"]["facts"]["grantsReplay"],false);
    assert_eq!(record["known"]["facts"]["rewards"].as_array().unwrap().len(),1);
    assert_eq!(record["known"]["facts"]["rewards"][0]["bid"],17211);assert_eq!(record["known"]["facts"]["rewards"][0]["num"],1);
    for command in [10500,10504,10301,10302,1199] {
        assert!(record["known"]["after"].as_array().unwrap().iter().any(|fact|fact["command"]==command));
    }
    let facts=&record["known"]["facts"];
    assert_eq!(facts["before"]["bag"]["items"]["945"]["quantity"],1);assert_eq!(facts["after"]["bag"]["items"]["945"]["quantity"],0);
    assert_eq!(facts["after"]["bag"]["items"]["19211"]["quantity"],1);
    assert_eq!(facts["before"]["bag"]["items"]["947"],facts["after"]["bag"]["items"]["947"]);
    assert_eq!(facts["before"]["assets"]["gold"],facts["after"]["assets"]["gold"]);
    assert_eq!(facts["before"]["assets"]["coin"],facts["after"]["assets"]["coin"]);
    let db=Connection::open_with_flags(&path,rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    assert_eq!(db.query_row::<u32,_,_>("SELECT COUNT(*) FROM entries",[],|row|row.get(0)).unwrap(),0);
    assert_eq!(fs::read(run.fixture.0.path().join("settings.protected")).unwrap(),protected);
    assert_eq!(fs::read(run.fixture.1.join("task_params.json")).unwrap(),config);
}

#[tokio::test]
async fn usegift_public44_normal_batch_unknown_blocks_new_normal_service_without_second_send_or_record_change() {
    let run=normal_gift_batch44(gift_fixture(gift_options(1),7).await,GiftWorld::new(7,1,17210),Fault::MissingAck).await;
    let row=&run.state.rows[0];assert_eq!(row.status,crate::batch::Status::Pending);assert_eq!(row.results[0].kind,Kind::Pending);
    assert_eq!(row.results[0].done,0);assert_eq!(row.remaining,vec!["usegift"]);assert_eq!(run.trace.uses.len(),1);
    let path=run.fixture.1.join("diamond_spending.sqlite3");let rows=gift_rows(&path);assert_eq!(rows.len(),1);assert_ne!(rows[0]["state"],"complete");
    let retry=public_gift(Box::pin(gift_fixture_source(gift_options(1),7,Some(run.fixture.1.clone()),NOW)).await,
        GiftWorld::new(7,1,17210),Fault::None).await;
    assert_eq!(retry.batch.unwrap().results[0].kind,Kind::Pending);assert!(retry.trace.uses.is_empty());
    assert!(!retry.trace.commands.contains(&10500));assert_eq!(gift_rows(&path),rows);
}

#[inline(never)]
fn cancel_normal_gift44(fixture:Fixture)->std::pin::Pin<Box<dyn std::future::Future<Output=(tempfile::TempDir,PathBuf,Vec<Value>)>>> {
    Box::pin(cancel_normal_gift44_inner(fixture))
}
async fn cancel_normal_gift44_inner(fixture:Fixture)->(tempfile::TempDir,PathBuf,Vec<Value>) {
    let Fixture {root,source,accounts:_,settings:_,authority,actor,peer,native_started}=fixture;
    let (service,execution,_http)=authority.arena315_into_service().await;
    let signal=Arc::new(tokio::sync::Notify::new());let mut world=GiftWorld::new(7,1,17210);world.abandon=Some(signal.clone());let mut peer=peer.unwrap();
    let queued=async {
        let mut original=Box::pin(service.run_admitted_tasks(vec!["usegift".into()],7,7,"ns_300".into(),execution));
        tokio::select! {biased;_=signal.notified()=>{},_result=&mut original=>panic!("receiver completed before the deliberate cancellation"),}
        drop(original);service.disconnect().await;
    };
    let ((),(),trace)=tokio::join!(queued,actor.unwrap().run(),gift_peer(&mut peer,&mut world,Fault::None,native_started,&source));
    assert_eq!(trace.uses.len(),1);let rows=gift_rows(&source.join("diamond_spending.sqlite3"));(root,source,rows)
}

#[tokio::test]
async fn usegift_public44_cancelled_receiver_and_changed_source_keep_the_same_unknown_on_normal_restart() {
    public_gift44_catalog();
    for source_changed in [false,true] {
        let (held,source,rows)=if source_changed {
            let run=public_gift(gift_fixture(gift_options(1),7).await,GiftWorld::new(7,1,17210),Fault::AfterAckSource).await;
            assert_eq!(run.batch.unwrap().results[0].kind,Kind::Pending);assert_eq!(run.trace.uses.len(),1);
            let rows=gift_rows(&run.fixture.1.join("diamond_spending.sqlite3"));(run.fixture.0,run.fixture.1,rows)
        }else{cancel_normal_gift44(gift_fixture(gift_options(1),7).await).await};
        assert_eq!(rows.len(),1);assert_ne!(rows[0]["state"],"complete");let attempt=rows[0]["before"]["attempt"].clone();
        let retry=public_gift(Box::pin(gift_fixture_source(gift_options(1),7,Some(source.clone()),NOW)).await,
            GiftWorld::new(7,1,17210),Fault::None).await;
        assert_eq!(retry.batch.unwrap().results[0].kind,Kind::Pending);assert!(retry.trace.uses.is_empty());assert!(!retry.trace.commands.contains(&10500));
        let after=gift_rows(&source.join("diamond_spending.sqlite3"));assert_eq!(after,rows);assert_eq!(after[0]["before"]["attempt"],attempt);drop(held);
    }
}

// Added definitions only. UNCOMPILED/UNRUN: root owns actual TCP/native gates.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
enum GiftReadFault {Timeout,Cancel,Partial,Malformed,Eof}
#[inline(never)]
fn gift_reads_read_lifecycle(fault:GiftReadFault)->std::pin::Pin<Box<dyn std::future::Future<Output=()>>> {
    Box::pin(gift_reads_read_lifecycle_inner(fault))
}
async fn gift_reads_read_lifecycle_inner(fault:GiftReadFault) {
    
    let fixture=gift_fixture(gift_options(1),7).await;
    let params=fs::read(fixture.source.join("task_params.json")).unwrap();
    let saved=fs::read(fixture.root.path().join("settings.protected")).unwrap();
    let accounts_saved=fs::read(&fixture.accounts).unwrap();
    let Fixture {root,source,accounts,settings:_,authority,actor,peer,native_started}=fixture;
    let(service,execution,_http)=authority.arena315_into_service().await;
    let actor=actor.unwrap();let observer=Observer {connected:actor.status.subscribe(),stop:actor.stop.clone(),
        activity_epoch:actor.activity_epoch.clone(),inventory_epoch:actor.inventory_epoch.clone(),diagnostic:actor.diagnostic.clone()};
    let mut peer=peer.unwrap();
    let active=async {
        let batch=service.run_admitted_tasks(vec!["usegift".into()],7,7,"ns_300".into(),execution.clone()).await.unwrap();
        assert_eq!(batch.results.len(),1);assert_eq!(batch.results[0].task,"usegift");
        assert_eq!(batch.results[0].done,0);assert_eq!(batch.results[0].kind,crate::free_rewards::Kind::Failed);
        tokio::time::timeout(Duration::from_secs(3),async {while observer.is_connected(){tokio::task::yield_now().await;}}).await.unwrap();
        assert!(!observer.is_connected());
        assert!(service.run_admitted_tasks(vec!["usegift".into()],7,7,"ns_300".into(),execution).await.is_err());
        service.disconnect().await;
    };
    let scripted=async {
        let mut commands=Vec::new();let mut selected=false;
        loop {
            let mut head=[0u8;4];if tokio::time::timeout(Duration::from_secs(12),peer.read_exact(&mut head)).await.unwrap().is_err(){break;}
            let length=u32::from_be_bytes(head)as usize;assert!((2..16*1024*1024).contains(&length));
            let mut bytes=vec![0;length];peer.read_exact(&mut bytes).await.unwrap();
            let command=u16::from_be_bytes(bytes[..2].try_into().unwrap());if command==1197{continue;}
            let request=Request111 {command,body:bytes[2..].to_vec(),complete:true,signature:needs_signature(command)};
            assert_eq!(decoded(&request),json!({}));commands.push(command);
            if command==10500 {
                selected=true;let mut reply=frame(10500,json!({"volume":100,"open_times":0,"item_list":GiftWorld::new(7,1,17210).items}));
                match fault {
                    GiftReadFault::Timeout=>tokio::time::sleep(Duration::from_secs(7)).await,
                    GiftReadFault::Cancel=>service.cancel(),
                    GiftReadFault::Partial=>{
                        let mut partial=reply.clone();partial.extend([0u8,0,0]);peer.write_all(&partial).await.unwrap();
                        tokio::time::sleep(Duration::from_secs(7)).await;
                    },
                    GiftReadFault::Malformed=>{
                        reply.push(0);let size=u32::from_be_bytes(reply[..4].try_into().unwrap())+1;reply[..4].copy_from_slice(&size.to_be_bytes());
                    },
                    GiftReadFault::Eof=>{peer.shutdown().await.unwrap();},
                }
                // A completed old-command frame arrives only after the timeout,
                // cancellation or corrupted window; it cannot answer a new task.
                let _=peer.write_all(&reply).await;
                let mut one=[0u8;1];assert!(tokio::time::timeout(Duration::from_secs(3),peer.read(&mut one)).await.unwrap().map_or(true,|n|n==0));
                break;
            }
            let reply=match command {
                1199=>frame(1199,json!({"time":NOW+native_started.elapsed().as_secs()as u32})),
                10300=>{let mut value=frame(10301,json!({"rid":7,"srv_id":"ns_300","name":"Fixture","lev":80}));
                    value.extend(frame(10302,GiftWorld::new(7,1,17210).wallet));value},
                _=>panic!("Unexpected pre-mutation usegift request {command}"),
            };
            peer.write_all(&reply).await.unwrap();
        }
        assert!(selected);assert_eq!(commands.iter().filter(|c|**c==10500).count(),1);
        assert!(!commands.iter().any(|c|matches!(*c,10515|13005|21308|21317)));
    };
    let((),(),())=tokio::join!(active,actor.run(),scripted);
    assert!(gift_rows(&source.join("diamond_spending.sqlite3")).is_empty());
    let journal=source.join("diamond_spending.sqlite3");
    if journal.exists(){let db=Connection::open_with_flags(&journal,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        let has_entries:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='entries')",[],|r|r.get(0)).unwrap();
        if has_entries{assert_eq!(db.query_row::<u32,_,_>("SELECT COUNT(*) FROM entries",[],|r|r.get(0)).unwrap(),0);}}
    assert_eq!(fs::read(source.join("task_params.json")).unwrap(),params);
    assert_eq!(fs::read(root.path().join("settings.protected")).unwrap(),saved);assert_eq!(fs::read(accounts).unwrap(),accounts_saved);
}
#[tokio::test]
async fn gift_reads_first_native_read_timeout_closes_original_socket_before_late_reply_or_second_service_execution(){gift_reads_read_lifecycle(GiftReadFault::Timeout).await;}
#[tokio::test]
async fn gift_reads_actual_read_then_service_cancel_closes_original_socket_without_mutation_or_native_attempt(){gift_reads_read_lifecycle(GiftReadFault::Cancel).await;}
#[tokio::test]
async fn gift_reads_full_reply_with_partial_tcp_tail_closes_before_late_same_command_is_reused(){gift_reads_read_lifecycle(GiftReadFault::Partial).await;}
#[tokio::test]
async fn gift_reads_malformed_native_read_closes_same_observer_and_preserves_original_source_and_settings(){gift_reads_read_lifecycle(GiftReadFault::Malformed).await;}
#[tokio::test]
async fn gift_reads_peer_eof_during_native_read_closes_without_fabricating_unknown_mutation(){gift_reads_read_lifecycle(GiftReadFault::Eof).await;}

#[tokio::test]
async fn gift_reads_two_completed_previews_keep_original_socket_usable_without_native_attempt_or_parameter_edits() {
    
    let fixture={let mut options=gift_options(1);options["dry_run"]=json!(true);gift_fixture(options,7).await};
    let params=fs::read(fixture.source.join("task_params.json")).unwrap();let saved=fs::read(fixture.root.path().join("settings.protected")).unwrap();
    let Fixture {root,source,accounts:_,settings:_,authority,actor,peer,native_started}=fixture;
    let(service,execution,http)=authority.arena315_into_service().await;http.repeat_first_pending_for_fixture(1);let actor=actor.unwrap();
    let observer=Observer {connected:actor.status.subscribe(),stop:actor.stop.clone(),activity_epoch:actor.activity_epoch.clone(),inventory_epoch:actor.inventory_epoch.clone(),diagnostic:actor.diagnostic.clone()};
    let mut peer=peer.unwrap();let mut world=GiftWorld::new(7,1,17210);
    let active=async {
        for _ in 0..2 {let batch=service.run_admitted_tasks(vec!["usegift".into()],7,7,"ns_300".into(),execution.clone()).await.unwrap();
            assert_eq!(batch.results[0].done,0);assert_eq!(batch.results[0].kind,crate::free_rewards::Kind::Skipped);assert!(observer.is_connected());}
        service.disconnect().await;
    };
    let((),(),trace)=tokio::join!(active,actor.run(),gift_peer(&mut peer,&mut world,Fault::None,native_started,&source));
    let(remaining,requests)=http.completed();assert_eq!(remaining,0);assert_eq!(requests.len(),3);assert_eq!(requests[0],requests[2]);assert_ne!(requests[0],requests[1]);
    assert!(trace.uses.is_empty());assert!(gift_rows(&source.join("diamond_spending.sqlite3")).is_empty());
    assert_eq!(fs::read(source.join("task_params.json")).unwrap(),params);assert_eq!(fs::read(root.path().join("settings.protected")).unwrap(),saved);
}

type GiftBoxRaw=(String,String,String,String);
fn gift_box_original_rows(path:&Path)->Vec<GiftBoxRaw> {
    let db=Connection::open_with_flags(path,rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let mut rows=db.prepare("SELECT id,identity,role_key,record_json FROM guildbox_attempts_v1 ORDER BY rowid").unwrap();
    let found=rows.query_map([],|row|Ok((row.get(0)?,row.get(1)?,row.get(2)?,row.get(3)?))).unwrap().collect::<Result<Vec<_>,_>>().unwrap();found
}
#[inline(never)]
fn gift_box_late_pending(point:&'static str,box_rid:u32,alias:bool)->std::pin::Pin<Box<dyn std::future::Future<Output=()>>> {
    Box::pin(gift_box_late_pending_inner(point,box_rid,alias))
}
async fn gift_box_late_pending_inner(point:&'static str,box_rid:u32,alias:bool) {
    let(_box_root,box_source)=Box::pin(super::guildbox_native_tests::guildbox_real_pending_for_gift_boundary(box_rid,alias)).await;
    let box_path=box_source.join("diamond_spending.sqlite3");let originals=gift_box_original_rows(&box_path);assert_eq!(originals.len(),1);
    let source_db=Connection::open_with_flags(&box_path,rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let sql:String=source_db.query_row("SELECT sql FROM sqlite_master WHERE name='guildbox_attempts_v1'",[],|row|row.get(0)).unwrap();drop(source_db);
    let fixture=gift_fixture(gift_options(1),7).await;let path=fixture.source.join("diamond_spending.sqlite3");
    let config=fs::read(fixture.source.join("task_params.json")).unwrap();let settings=fs::read(fixture.root.path().join("settings.protected")).unwrap();
    let inserted=originals.clone();let worker=Arc::new(std::sync::Mutex::new(None));let joined=worker.clone();
    crate::transport::usegift_native::set_test_hook(point,Box::new(move |_| {
        let db=Connection::open(&path).unwrap();db.busy_timeout(Duration::from_secs(5)).unwrap();
        let raw:String=db.query_row("SELECT record_json FROM usegift_attempts_v1",[],|row|row.get(0)).unwrap();
        let saved:Value=serde_json::from_str(&raw).unwrap();assert_eq!(saved["state"],if point=="handed-sql"{"reserved"}else{"handed"});
        assert!(saved["wire"].is_null());assert!(saved["ack"].is_null());
        db.execute_batch("BEGIN IMMEDIATE").unwrap();
        let handle=std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(120));db.execute_batch(&sql).unwrap();
            for row in inserted {db.execute("INSERT INTO guildbox_attempts_v1 VALUES (?,?,?,?)",rusqlite::params![row.0,row.1,row.2,row.3]).unwrap();}
            db.execute_batch("COMMIT").unwrap();
        });*joined.lock().unwrap()=Some(handle);
    }));
    let run=public_gift(fixture,GiftWorld::new(7,1,17210),Fault::None).await;
    worker.lock().unwrap().take().expect("actual post-reserve SQL hook reached").join().unwrap();
    let batch=run.batch.unwrap();let rows=gift_rows(&run.fixture.1.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),1);
    if box_rid==7 {
        assert_eq!(batch.results[0].done,0);assert!(matches!(batch.results[0].kind,Kind::Failed|Kind::Pending));assert!(run.trace.uses.is_empty());
        assert_eq!(rows[0]["state"],if point=="handed-sql"{"not_sent"}else{"handed"});
        if point=="wire-sql" {assert_eq!(batch.results[0].kind,Kind::Pending);}
        assert!(rows[0]["wire"].is_null());assert!(rows[0]["ack"].is_null());assert!(rows[0]["known"].is_null());
        if alias {assert_ne!(rows[0]["before"]["identity"].as_str().unwrap(),originals[0].1);}
    }else {
        assert_eq!(batch.results[0].kind,Kind::Completed);assert_eq!(batch.results[0].done,1);assert_eq!(run.trace.uses.len(),1);assert_eq!(rows[0]["state"],"complete");
    }
    assert_eq!(gift_box_original_rows(&run.fixture.1.join("diamond_spending.sqlite3")),originals);
    assert_eq!(gift_box_original_rows(&box_path),originals);
    assert_eq!(fs::read(run.fixture.1.join("task_params.json")).unwrap(),config);assert_eq!(fs::read(run.fixture.0.path().join("settings.protected")).unwrap(),settings);
}
#[tokio::test]
async fn usegift_late_real_box_pending_at_handed_and_wire_sql_blocks_same_role_before_socket_entry() {
    for point in ["handed-sql","wire-sql"] {gift_box_late_pending(point,7,false).await;}
}
#[tokio::test]
async fn usegift_late_real_box_pending_at_handed_and_wire_sql_blocks_original_same_role_alias() {
    for point in ["handed-sql","wire-sql"] {gift_box_late_pending(point,7,true).await;}
}
#[tokio::test]
async fn usegift_late_real_box_pending_for_different_role_preserves_original_native_completion() {
    for point in ["handed-sql","wire-sql"] {gift_box_late_pending(point,9,false).await;}
}

#[path="bossrealm_r2_gift_post_lock_tests.rs"]mod bossrealm_r2_post_lock;

/// Actual original public Gift unknown used by the independent endless2 cross-table definition.
pub(crate) async fn endless2_real_pending_gift(rid:u32)->(tempfile::TempDir,PathBuf){
 let fixture=gift_fixture(gift_options(1),rid).await;let run=public_gift(fixture,GiftWorld::new(rid,1,17210),Fault::MissingAck).await;
 assert_eq!(run.batch.unwrap().results[0].kind,Kind::Pending);assert_eq!(run.trace.uses.len(),1);assert_eq!(gift_rows(&run.fixture.1.join("diamond_spending.sqlite3")).len(),1);
 let(root,source,_,_)=run.fixture;(root,source)
}

#[path="endless2_r2_gift_post_lock_tests.rs"]mod endless2_r2_post_lock;
