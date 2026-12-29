//! Original public service + real TCP/SQLite definitions. Authored, UNRUN.
#[path="source_lifecycle_native_tests.rs"]
mod source_lifecycle;
use super::*;
use crate::free_rewards::Kind;
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
enum Fault {None,OwnPush,ShapeNewReward,ShapeGemstones,ShapeHoly,ShapeStorage,ShapeMetadata,ShapeDoubleRefund,MissingAck,SecondUnknown,Rejected,WrongAck,DuplicateAck,NoCounter,QuickDisagrees,NoReward,TicketDouble,GoldDip,GoldDeltaDip,CoinOvercredit,
    ForeignRole,RoleAdvance,RoleBeforeWrite,WrongRoleAdvance,LateCredit,LateBag,ChangedFresh,DuplicateCounter,Partial,Malformed,SourceAfterAck,CrossDay,Busy}
struct World {rid:u32,now:u32,used:u32,stage:u32,uses:u32,target:u32,items:Vec<Value>,wallet:Value,role:Value,reads:u32,abandon:Option<Arc<tokio::sync::Notify>>}
fn sweep_item(id:u32,bid:u32,quantity:u32,pos:u32)->Value {
    let codec=Codec::bundled().unwrap();let fields=&codec.schema.recv["10500"].iter().find(|f|f.name=="item_list").unwrap().fields;
    let mut row=defaults(fields);row["id"]=json!(id);row["base_id"]=json!(bid);row["quantity"]=json!(quantity);row["pos"]=json!(pos);row
}
fn sweep_push_row(command:u16,item:&Value,storage:u32)->Value {
    let codec=Codec::bundled().unwrap();let fields=&codec.schema.recv[&command.to_string()].iter().find(|field|field.name=="item_list").unwrap().fields;
    let mut row=defaults(fields);
    for (key,value) in item.as_object().unwrap() {row[key]=value.clone();}
    row["storage"]=json!(storage);row
}
fn sweep_update(item:&Value)->Vec<u8> {frame(10512,json!({"item_list":[sweep_push_row(10512,item,1)]}))}
impl World {
    fn new(rid:u32)->Self {Self {rid,now:NOW,used:0,stage:0,uses:0,target:10050,reads:0,
        items:vec![sweep_item(945,10003,10,1),sweep_item(946,10403,2,2)],
        wallet:data(10302,json!({"lev":80,"gold":10000,"red_gold":100,"coin":20000})),
        role:data(10301,json!({"rid":rid,"srv_id":"ns_300","name":"Fixture","lev":80})),abandon:None}}
    fn base(&self)->Value {assert!(matches!(self.target,10050|10080));let advanced=self.target==10080;
        data(13000,json!({"mode":1,"chapter_id":1,"dun_id":if advanced{10090}else{10060},"status":2,"is_first":1,"cool_time":0,
        "max_dun_id":self.target,"auto_num":self.used,"auto_num_max":10,"mode_list":[{"mode":1,"chapter_list":[{"chapter_id":1,"status":0,
        "dun_list":[{"dun_id":10050,"status":3,"cool_time":0,"auto_num":if self.target==10050{self.stage}else{0}},
            {"dun_id":10060,"status":if advanced{3}else{2},"cool_time":0,"auto_num":0},{"dun_id":10080,"status":if advanced{3}else{0},"cool_time":0,"auto_num":if advanced{self.stage}else{0}},
            {"dun_id":10090,"status":if advanced{2}else{0},"cool_time":0,"auto_num":0}]}]}]}))}
    fn grants(&self,fault:Fault)->Value {let mut rows=vec![json!({"bid":1,"num":10}),json!({"bid":10403,"num":2})];if fault==Fault::RoleAdvance||fault==Fault::WrongRoleAdvance {rows.push(json!({"bid":5,"num":20}));}json!(rows)}
    fn advance(&mut self,fault:Fault)->Vec<u8> {
        let free=self.used<3;self.uses+=1;
        if !free {let row=&mut self.items[0];row["quantity"]=json!(row["quantity"].as_u64().unwrap()-if fault==Fault::TicketDouble{2}else{1});}
        if fault!=Fault::NoCounter {self.used+=1;self.stage+=1;}
        if fault!=Fault::NoReward {
            if fault==Fault::ShapeNewReward {self.items.push(sweep_item(947,10403,2,3));}
            else {self.items[1]["quantity"]=json!(self.items[1]["quantity"].as_u64().unwrap()+2);}
            self.wallet["coin"]=json!(self.wallet["coin"].as_u64().unwrap()+10);
        }
        if fault==Fault::CrossDay {self.now+=86400;}
        let mut push=Vec::new();
        if fault==Fault::OwnPush {push.extend(frame(10305,json!({"assets":[{"label":1,"val":self.wallet["coin"]}]})));for row in &self.items {push.extend(sweep_update(row));}}
        if fault==Fault::ShapeNewReward {
            push.extend(frame(10510,json!({"item_list":[sweep_push_row(10510,self.items.last().unwrap(),1)]})));
        }
        if matches!(fault,Fault::ShapeGemstones|Fault::ShapeHoly|Fault::ShapeStorage|Fault::ShapeMetadata|Fault::ShapeDoubleRefund) {
            let mut row=sweep_push_row(10512,&self.items[0],1);
            match fault {
                Fault::ShapeGemstones=>row["gemstones"]=json!([{"lev":1}]),
                Fault::ShapeHoly=>row["holy_eqm_attr"]=json!([{"pos":1,"attr_id":1,"attr_val":1}]),
                Fault::ShapeStorage=>row["storage"]=json!(2),Fault::ShapeMetadata=>row["pos"]=json!(999),
                Fault::ShapeDoubleRefund=>row["quantity"]=json!(row["quantity"].as_u64().unwrap()-1),_=>unreachable!(),
            }
            push.extend(frame(10512,json!({"item_list":[row]})));
            if fault==Fault::ShapeDoubleRefund {push.extend(sweep_update(&self.items[0]));}
        }
        if matches!(fault,Fault::GoldDip|Fault::GoldDeltaDip) {
            if fault==Fault::GoldDip {let mut dip=self.wallet.clone();dip["gold"]=json!(9990);push.extend(frame(10302,dip));push.extend(frame(10302,self.wallet.clone()));}
            else {push.extend(frame(10305,json!({"assets":[{"label":3,"val":9990}]})));push.extend(frame(10305,json!({"assets":[{"label":3,"val":10000}]})));}
        }
        if fault==Fault::CoinOvercredit {let mut over=self.wallet.clone();over["coin"]=json!(over["coin"].as_u64().unwrap()+1);push.extend(frame(10302,over));}
        if matches!(fault,Fault::RoleAdvance|Fault::WrongRoleAdvance) {
            self.wallet["lev"]=json!(2);self.wallet["exp"]=json!(10);self.role["lev"]=json!(2);self.role["exp_max"]=json!(360);self.role["exp_total_nextlev"]=json!(480);
            let mut role=self.role.clone();if fault==Fault::WrongRoleAdvance {role["power"]=json!(99);}push.extend(frame(10301,role));
        }
        if fault==Fault::ForeignRole {let mut role=self.role.clone();role["rid"]=json!(self.rid+1);push.extend(frame(10301,role));}
        push
    }
}
#[derive(Default)]
struct Trace {commands:Vec<u16>,writes:Vec<Value>}
async fn sweep_peer(peer:&mut TcpStream,world:&mut World,fault:Fault,started:Instant,source:&Path)->Trace {
    let mut trace=Trace::default();
    loop {
        let mut header=[0u8;4];let read=tokio::time::timeout(Duration::from_secs(180),peer.read_exact(&mut header)).await.expect("original Story watchdog180s");if read.is_err(){break;}
        let length=u32::from_be_bytes(header) as usize;assert!((2..16*1024*1024).contains(&length));let mut bytes=vec![0;length];if peer.read_exact(&mut bytes).await.is_err(){break;}
        let command=u16::from_be_bytes(bytes[..2].try_into().unwrap());if command==1197 {continue;}
        trace.commands.push(command);let request=Request111 {command,body:bytes[2..].to_vec(),complete:true,signature:needs_signature(command)};let value=decoded(&request);
        let mut reply=match command {
            1199=>frame(1199,json!({"time":world.now+started.elapsed().as_secs() as u32})),
            13000=>{world.reads+=1;let mut base=world.base();if fault==Fault::ChangedFresh&&world.reads==3 {base["auto_num"]=json!(1);}let mut bytes=frame(13000,base);
                if fault==Fault::DuplicateCounter&&world.uses==0 {bytes.extend(bytes.clone());}
                if fault==Fault::RoleBeforeWrite&&world.uses==0 {bytes.extend(frame(10301,world.role.clone()));}bytes},
            13006=>frame(13006,json!({"auto_num":world.used+u32::from(world.uses>0&&fault==Fault::QuickDisagrees),"auto_num_max":10})),
            10500=>{let mut bytes=frame(10500,json!({"volume":100,"open_times":0,"item_list":[world.items[0].clone()]}));bytes.extend(frame(10504,json!({"item_list":world.items[1..].to_vec()})));bytes},
            10501..=10503=>frame(command,json!({"volume":100,"open_times":0,"item_list":[]})),
            10300=>{let mut bytes=frame(10301,world.role.clone());bytes.extend(frame(10302,world.wallet.clone()));
                if world.uses>0&&fault==Fault::LateCredit {bytes.extend(frame(10305,json!({"assets":[{"label":1,"val":world.wallet["coin"].as_u64().unwrap()-1}]})));}
                if world.uses>0&&fault==Fault::LateBag {let mut row=world.items[1].clone();row["quantity"]=json!(0);bytes.extend(sweep_update(&row));}bytes},
            20030=>frame(20030,json!({"is_in_combat":u32::from(fault==Fault::Busy)})),
            13005=>{
                assert_eq!(value,json!({"dun_id":world.target,"num":1}));trace.writes.push(value);
                if fault==Fault::Rejected {world.uses+=1;frame(13005,json!({"code":0,"dun_id":world.target,"num":1,"items":[]}))}
                else {let pushes=world.advance(fault);
                    if fault==Fault::SourceAfterAck {equal_replace(&source.join("task_params.json"));}
                    if fault==Fault::MissingAck||fault==Fault::SecondUnknown&&world.uses==2 {if let Some(signal)=world.abandon.take(){signal.notify_one();}continue;}
                    let mut bytes=frame(13005,json!({"code":1,"dun_id":if fault==Fault::WrongAck{10080}else{world.target},"num":1,"items":world.grants(fault)}));
                    if fault==Fault::DuplicateAck {bytes.extend(bytes.clone());}bytes.extend(pushes);bytes}
            },
            _=>panic!("unexpected Story command {command}"),
        };
        if world.uses==0&&command==13000&&fault==Fault::Partial {reply.extend([0u8,0,0]);}
        if world.uses==0&&command==13000&&fault==Fault::Malformed {reply.push(0);let size=u32::from_be_bytes(reply[..4].try_into().unwrap())+1;reply[..4].copy_from_slice(&size.to_be_bytes());}
        if peer.write_all(&reply).await.is_err(){break;}
        if command==13005 {if let Some(signal)=world.abandon.take(){signal.notify_one();}}
    }trace
}
fn sweep_options(times:u32)->Value {json!({"times":times,"use_max":true,"allow_tickets":true,"dry_run":false})}
#[inline(never)]
fn sweep_fixture(options:Value,rid:u32)->std::pin::Pin<Box<dyn std::future::Future<Output=Fixture>>> {Box::pin(sweep_fixture_source(options,rid,None,NOW))}
async fn sweep_fixture_source(options:Value,rid:u32,shared:Option<PathBuf>,epoch:u32)->Fixture {
    let root=tempfile::tempdir().unwrap();let existing=shared.is_some();let source=shared.unwrap_or_else(||root.path().join("legacy"));
    if !existing {fs::create_dir(&source).unwrap();fs::write(source.join("task_params.json"),serde_json::to_vec(&json!({"arena":options235(0),"sweep":options})).unwrap()).unwrap();}
    // A stable original caretaker leaf belongs to the imported provenance.
    // Separate below: an absent-at-import leaf created later still blocks switch.
    if !existing {fs::write(source.join("unattended.lock"),b"").unwrap();}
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

const LOCAL_SWEEP_ACCOUNTS: [&str; 2] = ["local-sweep-primary", "local-sweep-alias"];

type PreparedSweepResult = (crate::tasks::Batch, Trace);

#[inline(never)]
fn prepared_local_sweep<'a>(
    root: &'a Path, source: &'a Path, account: &'static str, now: u32, fault: Fault,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = PreparedSweepResult> + 'a>> {
    Box::pin(async move {
        let _catalog = crate::tasks::recruit_entry180_fixture::SweepEntry::enter();
        let store = Store::new(root.join("settings-v1.protected"));
        let settings = store.snapshot().unwrap();
        let execution = ExecutionAdmission::load(&store, settings.revision.as_deref(), &root.join("free-rewards-v1.sqlite3"))
            .unwrap().for_daily_dungeon_lobby();
        let accounts = AccountStore::new(root.join("accounts-v1.json"));
        let library = accounts.snapshot().unwrap();
        let id = library.accounts.iter().find(|row| row.account == account).unwrap().id.clone();
        let selected = accounts.select_batch(library.revision.as_deref(), &[id.clone()]).unwrap();
        let guard = selected.guard_for(&id).unwrap().unwrap();
        let (session, mut actor, mut peer, scope, _) = crate::transport::close_diagnostic_tests::seeded_actor274(7, now).await;
        actor.heartbeat_interval = Duration::from_secs(600);
        let started = actor.native_clock.as_ref().unwrap().sampled_at_for_test();
        let clock = actor.native_clock.as_ref().unwrap().observation(session.scope_nonce()).unwrap();
        let role = crate::login::gateway::Role { rid: 7, server_id: "ns_300".into(), name: "Fixture".into(), level: 80 };
        let authority = Authority::selected_account274(&root.join("leases"), session, scope, clock,
            Constraints::role_day(), execution, guard, Purpose::Manual, role, account).await;
        let (service, execution, http) = authority.arena315_into_service().await;
        http.repeat_first_pending_for_fixture(1);
        let mut world = World::new(7);
        world.now = now;
        let call = async {
            let batch = service.run_prepared_tasks(vec!["sweep".into()], 7, 7, "ns_300".into(), execution).await;
            service.disconnect().await;
            batch.unwrap()
        };
        let (batch, (), trace) = tokio::join!(call, actor.run(), sweep_peer(&mut peer, &mut world, fault, started, source));
        assert_eq!(http.completed().0, 0);
        (batch, trace)
    })
}

#[tokio::test]
async fn story_local_workspace_sweep_keeps_completed_prefix_and_blocks_same_role_alias_after_restart() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    let path = root.join("settings-v1.protected");
    let store = Store::new(path.clone());
    let saved = store.create_local_workspace(None).unwrap();
    store.save_task(saved.revision.as_deref(), "sweep", json!({"times":2,"use_max":true,"allow_tickets":false,"dry_run":false})).unwrap();
    let source = store.legacy_source().unwrap().unwrap();
    let account_path = root.join("accounts-v1.json");
    let accounts = AccountStore::new(account_path.clone());
    let mut revision = None;
    for account in LOCAL_SWEEP_ACCOUNTS {
        let mut row = NewAccount::temporary(account.into(), "synthetic-password".into(), Channel::Gjx);
        row.binding = Some(Binding { rid: 7, server_id: "ns_300".into(), name: "Fixture".into() });
        revision = accounts.add(revision.as_deref(), row).unwrap().revision;
    }
    let settings_bytes = fs::read(&path).unwrap();
    let account_bytes = fs::read(&account_path).unwrap();
    let journal = source.join("diamond_spending.sqlite3");
    assert!(!journal.exists());
    assert!(!source.join("task_params.json").exists());

    let (first, trace) = prepared_local_sweep(root, &source, LOCAL_SWEEP_ACCOUNTS[0], NOW, Fault::SecondUnknown).await;
    assert_eq!(first.results[0].kind, Kind::Pending, "{}", first.results[0].detail);
    assert_eq!(first.results[0].done, 1);
    assert_eq!(trace.writes, [json!({"dun_id":10050,"num":1}), json!({"dun_id":10050,"num":1})]);
    let rows = sweep_rows(&journal);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["state"], "complete");
    assert_eq!(rows[0]["before"]["plan"]["free"], true);
    assert_ne!(rows[1]["state"], "complete");
    let receipt = fs::read(receipt_path(&source, 7)).unwrap();
    assert!(!serde_json::from_slice::<Value>(&receipt).unwrap()["pending"].is_null());
    let (retry, trace) = prepared_local_sweep(root, &source, LOCAL_SWEEP_ACCOUNTS[1], NOW+86400, Fault::None).await;
    assert_eq!(retry.results[0].kind, Kind::Pending, "{}", retry.results[0].detail);
    assert!(trace.writes.is_empty());
    assert!(!trace.commands.contains(&13000));
    assert_eq!(sweep_rows(&journal), rows);
    assert_eq!(fs::read(receipt_path(&source, 7)).unwrap(), receipt);
    let db = Connection::open_with_flags(&journal, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    assert_eq!(db.query_row::<u32,_,_>("SELECT COUNT(*) FROM entries", [], |r| r.get(0)).unwrap(), 0);
    drop(db);
    assert_eq!(fs::read(path).unwrap(), settings_bytes);
    assert_eq!(fs::read(account_path).unwrap(), account_bytes);
    assert!(!source.join("task_params.json").exists());

    const PASSWORD: &str = "synthetic-sweep-transfer";
    let mut sealed = Vec::new();
    crate::migration::export(root, PASSWORD, |bytes| {
        sealed.extend_from_slice(bytes);
        Ok(())
    }).unwrap();
    let device = tempfile::tempdir().unwrap();
    assert!(crate::migration::import(device.path(), &sealed, PASSWORD).unwrap().generation_changed);
    let active = crate::migration::generation::folder(device.path()).unwrap();
    let received = Store::new(active.join("settings-v1.protected")).legacy_source().unwrap().unwrap();
    assert_ne!(received, source);
    assert_eq!(sweep_rows(&received.join("diamond_spending.sqlite3")), rows);
    assert_eq!(fs::read(receipt_path(&received, 7)).unwrap(), receipt);
    let (retry, trace) = prepared_local_sweep(&active, &received, LOCAL_SWEEP_ACCOUNTS[1], NOW+86400, Fault::None).await;
    assert_eq!(retry.results[0].kind, Kind::Pending, "{}", retry.results[0].detail);
    assert!(trace.writes.is_empty());
    assert!(!trace.commands.contains(&13000));
    assert_eq!(sweep_rows(&received.join("diamond_spending.sqlite3")), rows);
}

struct Run {batch:Result<crate::tasks::Batch,String>,trace:Trace,fixture:(tempfile::TempDir,PathBuf,PathBuf,Store)}
#[inline(never)]
fn public_sweep(fixture:Fixture,world:World,fault:Fault)->std::pin::Pin<Box<dyn std::future::Future<Output=Run>>> {Box::pin(public_sweep_inner(fixture,world,fault))}
async fn public_sweep_inner(fixture:Fixture,mut world:World,fault:Fault)->Run {
    let _catalog=crate::tasks::recruit_entry180_fixture::SweepEntry::enter();
    let Fixture {root,source,accounts,settings,authority,actor,peer,native_started}=fixture;
    let (service,execution,http)=authority.arena315_into_service().await;let mut peer=peer.unwrap();let rid=world.rid;
    let queued=async {assert!(service.run_tasks(vec!["sweep".into()],7,rid,"ns_300".into(),execution.reward_admission().clone()).await.is_err());
        let result=service.run_admitted_tasks(vec!["sweep".into()],7,rid,"ns_300".into(),execution).await;service.disconnect().await;result};
    let (batch,(),trace)=tokio::join!(queued,actor.unwrap().run(),sweep_peer(&mut peer,&mut world,fault,native_started,&source));
    assert_eq!(http.completed().0,if batch.is_ok(){0}else{2});Run {batch,trace,fixture:(root,source,accounts,settings)}
}
fn sweep_rows(path:&Path)->Vec<Value> {
    if !path.exists(){return vec![];}let db=Connection::open_with_flags(path,rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let present:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='story_sweep_attempts_v1')",[],|row|row.get(0)).unwrap();if !present{return vec![];}
    let mut statement=db.prepare("SELECT record_json FROM story_sweep_attempts_v1 ORDER BY rowid").unwrap();let rows=statement.query_map([],|row|row.get::<_,String>(0)).unwrap().map(|raw|serde_json::from_str(&raw.unwrap()).unwrap()).collect();rows
}
fn receipt_path(source:&Path,rid:u32)->PathBuf {source.join("story_sweep_receipts").join(format!("{}.json",crate::legacy_giftcode::role_digest(rid,"ns_300").unwrap()))}
fn replace_receipt(path:&Path) {let bytes=fs::read(path).unwrap();let retained=path.parent().unwrap().parent().unwrap().join(format!("story-retained-{}",uuid::Uuid::new_v4().simple()));fs::rename(path,retained).unwrap();fs::write(path,bytes).unwrap();}
fn legacy_receipt(source:&Path,rid:u32,pending:Value) {let path=receipt_path(source,rid);fs::create_dir_all(path.parent().unwrap()).unwrap();fs::write(path,serde_json::to_vec(&json!({"version":1,"role":[rid,"ns_300"],"pending":pending})).unwrap()).unwrap();}
fn old_pending()->Value {json!({"day":1,"dun_id":10050,"num":1,"auto_num":0,"stage_auto_num":0,"origin":"reservedBeforeSend","evidence":{}})}

#[tokio::test]
async fn story_public_free_three_then_two_tickets_times99_stops_at_fixed_stage_without_diamonds_or_setting_edits() {
    let fixture=sweep_fixture(sweep_options(99),7).await;let saved=fs::read(fixture.root.path().join("settings.protected")).unwrap();let config=fs::read(fixture.source.join("task_params.json")).unwrap();
    let mut world=World::new(7);world.target=10080;let run=public_sweep(fixture,world,Fault::None).await;let batch=run.batch.unwrap();
    assert_eq!(batch.results[0].kind,Kind::Completed);assert_eq!(batch.results[0].done,5);assert_eq!(run.trace.writes.len(),5);assert!(run.trace.writes.iter().all(|v|v==&json!({"dun_id":10080,"num":1})));assert!(batch.remaining.is_empty());
    let rows=sweep_rows(&run.fixture.1.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),5);assert!(rows.iter().all(|r|r["state"]=="complete"));
    assert_eq!(rows.iter().filter(|r|r["before"]["plan"]["free"]==true).count(),3);assert_eq!(rows.iter().filter(|r|r["before"]["plan"]["free"]==false).count(),2);
    assert!(serde_json::from_slice::<Value>(&fs::read(receipt_path(&run.fixture.1,7)).unwrap()).unwrap()["pending"].is_null());
    assert_eq!(Connection::open(run.fixture.1.join("diamond_spending.sqlite3")).unwrap().query_row::<u32,_,_>("SELECT COUNT(*) FROM entries",[],|r|r.get(0)).unwrap(),0);
    assert_eq!(fs::read(run.fixture.0.path().join("settings.protected")).unwrap(),saved);assert_eq!(fs::read(run.fixture.1.join("task_params.json")).unwrap(),config);
}
#[tokio::test]
async fn story_public_preview_and_explicit_zero_false_keep_original_readonly_paths_and_no_journal_or_receipt_creation() {
    for options in [json!({}),json!({"times":0,"dry_run":false}),json!({"times":99,"dry_run":true,"use_max":false})] {
        let zero=options["times"]==0;let run=public_sweep(sweep_fixture(options,7).await,World::new(7),Fault::None).await;
        let batch=run.batch.unwrap();assert_eq!(batch.results[0].kind,Kind::Skipped);assert_eq!(batch.results[0].done,0);assert!(run.trace.writes.is_empty());
        assert!(!run.fixture.1.join("diamond_spending.sqlite3").exists());assert!(!run.fixture.1.join("story_sweep_receipts").exists());
        assert_eq!(run.trace.commands.iter().filter(|c|**c==13000).count(),usize::from(!zero));assert_eq!(run.trace.commands.iter().filter(|c|**c==13006).count(),usize::from(!zero));assert!(!run.trace.commands.contains(&10500));
    }
}
#[tokio::test]
async fn story_public_no_current_boss_no_eligible_exhausted_or_no_tickets_never_send_another_target() {
    for case in 0..5 {let mut options=sweep_options(99);let mut world=World::new(7);
        match case {0=>options["use_max"]=json!(false),1=>world.stage=5,2=>world.used=10,3=>{world.used=3;world.items[0]["quantity"]=json!(0);},_=>{world.used=3;options["allow_tickets"]=json!(false);}}
        let run=public_sweep(sweep_fixture(options,7).await,world,Fault::None).await;assert_eq!(run.batch.unwrap().results[0].done,0);assert!(run.trace.writes.is_empty());assert!(sweep_rows(&run.fixture.1.join("diamond_spending.sqlite3")).is_empty());
    }
}
#[tokio::test]
async fn story_public_global_server_ceiling_and_saved_false_ticket_flag_stop_exactly_at_original_limit() {
    for (used,tickets,expected) in [(9,true,1),(0,false,3)] {let mut options=sweep_options(99);options["allow_tickets"]=json!(tickets);let mut world=World::new(7);world.used=used;
        let run=public_sweep(sweep_fixture(options,7).await,world,Fault::None).await;assert_eq!(run.batch.unwrap().results[0].done,expected);assert_eq!(run.trace.writes.len(),expected);
    }
}
#[tokio::test]
async fn story_native_stale_duplicate_partial_malformed_busy_and_role_before_write_refuse_without_reservation_or_write() {
    for fault in [Fault::ChangedFresh,Fault::DuplicateCounter,Fault::Partial,Fault::Malformed,Fault::Busy,Fault::RoleBeforeWrite] {
        let run=public_sweep(sweep_fixture(sweep_options(5),7).await,World::new(7),fault).await;let batch=run.batch.unwrap();assert_eq!(batch.results[0].done,0,"{fault:?}");assert_eq!(batch.results[0].kind,Kind::Failed,"{fault:?}");assert!(run.trace.writes.is_empty());assert!(sweep_rows(&run.fixture.1.join("diamond_spending.sqlite3")).is_empty());
    }
}
#[tokio::test]
async fn story_native_ack_only_missing_counter_rewards_credit_late_state_day_source_and_foreign_role_stay_unknown_no_replay() {
    for fault in [Fault::MissingAck,Fault::WrongAck,Fault::DuplicateAck,Fault::NoCounter,Fault::QuickDisagrees,Fault::NoReward,Fault::LateCredit,Fault::LateBag,Fault::CrossDay,Fault::SourceAfterAck,Fault::ForeignRole] {
        let run=public_sweep(sweep_fixture(sweep_options(5),7).await,World::new(7),fault).await;let batch=run.batch.unwrap();assert_eq!(batch.results[0].kind,Kind::Pending,"{fault:?}");assert_eq!(batch.results[0].done,0);assert_eq!(run.trace.writes.len(),1);assert_eq!(batch.remaining,vec!["sweep"]);
        let rows=sweep_rows(&run.fixture.1.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),1);assert_ne!(rows[0]["state"],"complete");assert!(!serde_json::from_slice::<Value>(&fs::read(receipt_path(&run.fixture.1,7)).unwrap()).unwrap()["pending"].is_null());
    }
}
#[tokio::test]
async fn story_native_every_intermediate_gold_asset_ticket_and_award_deduction_is_checked_before_complete() {
    for fault in [Fault::GoldDip,Fault::GoldDeltaDip,Fault::CoinOvercredit,Fault::TicketDouble] {let mut world=World::new(7);if fault==Fault::TicketDouble {world.used=3;}
        let run=public_sweep(sweep_fixture(sweep_options(5),7).await,world,fault).await;let batch=run.batch.unwrap();assert_eq!(batch.results[0].kind,Kind::Pending,"{fault:?}");assert_eq!(batch.results[0].done,0);assert_eq!(run.trace.writes.len(),1);assert_ne!(sweep_rows(&run.fixture.1.join("diamond_spending.sqlite3"))[0]["state"],"complete");
    }
}
#[tokio::test]
async fn story_native_own_delivery_pushes_then_full_rereads_confirm_free_to_ticket_transition_without_double_credit() {
    let run=public_sweep(sweep_fixture(sweep_options(4),7).await,World::new(7),Fault::OwnPush).await;let batch=run.batch.unwrap();assert_eq!(batch.results[0].kind,Kind::Completed);assert_eq!(batch.results[0].done,4);assert_eq!(run.trace.writes.len(),4);
    let rows=sweep_rows(&run.fixture.1.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),4);assert!(rows.iter().all(|r|r["state"]=="complete"));assert_eq!(rows[3]["known"]["facts"]["tickets"],1);assert_eq!(rows[3]["known"]["facts"]["after"]["assets"]["gold"],10000);
}
#[tokio::test]
async fn story_native_same_identity_attributable_level_push_settles_and_anomalous_role_advance_stays_pending() {
    for fault in [Fault::RoleAdvance,Fault::WrongRoleAdvance] {let mut world=World::new(7);world.wallet["lev"]=json!(1);world.wallet["exp"]=json!(110);world.role["lev"]=json!(1);world.role["exp_max"]=json!(120);world.role["exp_total_nextlev"]=json!(120);
        let run=public_sweep(sweep_fixture(sweep_options(1),7).await,world,fault).await;let batch=run.batch.unwrap();assert_eq!(batch.results[0].done,usize::from(fault==Fault::RoleAdvance));assert_eq!(batch.results[0].kind,if fault==Fault::RoleAdvance{Kind::Completed}else{Kind::Pending});assert_eq!(run.trace.writes.len(),1);
    }
}
#[tokio::test]
async fn story_native_only_exact_code_zero_rejection_clears_this_legacy_pending_and_never_retries() {
    let run=public_sweep(sweep_fixture(sweep_options(5),7).await,World::new(7),Fault::Rejected).await;let batch=run.batch.unwrap();assert_eq!(batch.results[0].kind,Kind::Failed);assert_eq!(batch.results[0].done,0);assert_eq!(run.trace.writes.len(),1);assert_eq!(sweep_rows(&run.fixture.1.join("diamond_spending.sqlite3"))[0]["state"],"rejected");assert!(serde_json::from_slice::<Value>(&fs::read(receipt_path(&run.fixture.1,7)).unwrap()).unwrap()["pending"].is_null());
}
#[tokio::test]
async fn story_native_confirmed_prefix_unknown_survives_restart_alias_and_new_day_without_any_new_game_query() {
    let run=public_sweep(sweep_fixture(sweep_options(5),7).await,World::new(7),Fault::SecondUnknown).await;let batch=run.batch.unwrap();assert_eq!(batch.results[0].done,1);assert_eq!(batch.results[0].kind,Kind::Pending);assert_eq!(run.trace.writes.len(),2);
    let path=run.fixture.1.join("diamond_spending.sqlite3");let rows=sweep_rows(&path);assert_eq!(rows.len(),2);assert_eq!(rows[0]["state"],"complete");assert_ne!(rows[1]["state"],"complete");
    let identity=crate::spending::identity("alias","obug",7,"ns_300").unwrap();let journal=crate::economic::Journal::for_role(&path,&identity,7,"ns_300").unwrap();assert!(journal.story_sweep_pending().unwrap());assert_eq!(journal.check_admission(crate::economic::Domain::Donation),Err(crate::economic::Error::Pending));
    let next=NOW+86400;let fixture=sweep_fixture_source(sweep_options(5),7,Some(run.fixture.1.clone()),next).await;let mut world=World::new(7);world.now=next;
    let retry=public_sweep(fixture,world,Fault::None).await;assert_eq!(retry.batch.unwrap().results[0].kind,Kind::Pending);assert!(retry.trace.writes.is_empty());assert!(!retry.trace.commands.contains(&13000));assert_eq!(sweep_rows(&path),rows);
}
#[tokio::test]
async fn story_native_other_role_can_settle_on_same_database_with_original_unknown_role_unchanged() {
    let blocked=public_sweep(sweep_fixture(sweep_options(1),7).await,World::new(7),Fault::MissingAck).await;assert_eq!(blocked.batch.unwrap().results[0].kind,Kind::Pending);let path=blocked.fixture.1.join("diamond_spending.sqlite3");let old=sweep_rows(&path);
    let fixture=sweep_fixture_source(sweep_options(1),9,Some(blocked.fixture.1.clone()),NOW).await;let run=public_sweep(fixture,World::new(9),Fault::None).await;assert_eq!(run.batch.unwrap().results[0].done,1);let rows=sweep_rows(&path);assert_eq!(rows.len(),2);assert_eq!(rows[0],old[0]);assert_eq!(rows[1]["state"],"complete");
}
#[tokio::test]
async fn story_legacy_pending_without_native_database_blocks_execution_but_preserves_preview_and_imported_evidence() {
    for preview in [false,true] {let mut options=sweep_options(5);options["dry_run"]=json!(preview);let fixture=sweep_fixture(options,7).await;
        let mut pending=old_pending();pending["origin"]=json!("importedUnknown");pending["evidence"]=json!({"old":"a".repeat(64)});legacy_receipt(&fixture.source,7,pending);let raw=fs::read(receipt_path(&fixture.source,7)).unwrap();
        let run=public_sweep(fixture,World::new(7),Fault::None).await;assert_eq!(run.batch.unwrap().results[0].kind,if preview{Kind::Skipped}else{Kind::Pending});assert!(run.trace.writes.is_empty());assert_eq!(run.trace.commands.iter().filter(|c|**c==13000).count(),usize::from(preview));assert_eq!(fs::read(receipt_path(&run.fixture.1,7)).unwrap(),raw);assert!(!run.fixture.1.join("diamond_spending.sqlite3").exists());
    }
}
#[tokio::test]
async fn story_native_real_sql_wait_rechecks_source_and_cancel_and_never_enters_wire_after_drift() {
    for cancel in [false,true] {let fixture=sweep_fixture(sweep_options(1),7).await;let source=fixture.source.clone();let path=source.join("diamond_spending.sqlite3");let (done,ended)=std::sync::mpsc::channel();
        crate::transport::story_sweep_native::set_test_hook("wire-sql",Box::new(move|token| {let db=Connection::open(&path).unwrap();db.execute_batch("BEGIN EXCLUSIVE").unwrap();std::thread::spawn(move||{std::thread::sleep(Duration::from_millis(120));if cancel{token.cancel();}else{equal_replace(&source.join("task_params.json"));}db.execute_batch("ROLLBACK").unwrap();done.send(()).unwrap();});}));
        let run=public_sweep(fixture,World::new(7),Fault::None).await;ended.recv_timeout(Duration::from_secs(5)).unwrap();let batch=run.batch.unwrap();assert_eq!(batch.results[0].done,0);assert!(run.trace.writes.is_empty());let rows=sweep_rows(&run.fixture.1.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),1);assert_ne!(rows[0]["state"],"complete");
    }
}
#[tokio::test]
async fn story_native_complete_commit_fact_survives_legacy_receipt_replacement_without_double_count_or_foreign_cleanup() {
    let fixture=sweep_fixture(sweep_options(5),7).await;let path=receipt_path(&fixture.source,7);let changed=path.clone();
    crate::transport::story_sweep_native::set_test_hook("before-receipt-clear",Box::new(move|_|replace_receipt(&changed)));
    let run=public_sweep(fixture,World::new(7),Fault::None).await;let batch=run.batch.unwrap();assert_eq!(batch.results[0].done,1);assert_eq!(batch.results[0].kind,Kind::Pending);assert_eq!(run.trace.writes.len(),1);
    let rows=sweep_rows(&run.fixture.1.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),1);assert_eq!(rows[0]["state"],"complete");assert!(!serde_json::from_slice::<Value>(&fs::read(path).unwrap()).unwrap()["pending"].is_null());assert_eq!(batch.results[0].evidence[0]["nativeFacts"].as_array().unwrap().len(),1);
}
#[tokio::test]
async fn story_native_complete_commit_fact_survives_source_or_account_drift_and_cancellation_exactly_once() {
    for case in 0..3 {let fixture=sweep_fixture(sweep_options(5),7).await;let source=fixture.source.join("task_params.json");let accounts=fixture.accounts.clone();
        crate::transport::story_sweep_native::set_commit_fixture("complete",Box::new(move||{if case==0{equal_replace(&source);}else if case==1{equal_replace(&accounts);}else{let _=fs::read(&source).unwrap();}}));
        if case==2 {crate::transport::story_sweep_native::set_test_hook("before-receipt-clear",Box::new(move|token|token.cancel()));}
        let run=public_sweep(fixture,World::new(7),Fault::None).await;let batch=run.batch.unwrap();assert_eq!(batch.results[0].done,1,"case {case}");assert_eq!(run.trace.writes.len(),1);let rows=sweep_rows(&run.fixture.1.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),1);assert_eq!(rows[0]["state"],"complete");assert_eq!(batch.results[0].evidence[0]["nativeFacts"].as_array().unwrap().len(),1);
    }
}
#[tokio::test]
async fn story_source_switch_and_protected_updater_reject_python_pending_with_no_db_or_no_native_table() {
    for database in [false,true] {let fixture=sweep_fixture(sweep_options(1),7).await;legacy_receipt(&fixture.source,7,old_pending());
        if database {let db=Connection::open(fixture.source.join("diamond_spending.sqlite3")).unwrap();db.execute_batch("CREATE TABLE old_marker(value TEXT)").unwrap();}
        let path=receipt_path(&fixture.source,7);let raw=fs::read(&path).unwrap();let saved=fixture.settings.snapshot().unwrap();let other=fixture.root.path().join("other");fs::create_dir(&other).unwrap();fs::write(other.join("task_params.json"),b"{}").unwrap();
        assert!(fixture.settings.import_folder(saved.revision.as_deref(),&other).is_err());assert!(fixture.settings.guildboss_replacement_guard().is_err());assert_eq!(fs::read(path).unwrap(),raw);assert_eq!(fixture.settings.snapshot().unwrap().revision,saved.revision);
    }
}
#[tokio::test]
async fn story_source_switch_rechecks_original_root_file_directory_and_late_pending_before_commit() {
    for case in 0..4 {let fixture=sweep_fixture(sweep_options(1),7).await;legacy_receipt(&fixture.source,7,Value::Null);let source=fixture.source.clone();let receipt=receipt_path(&source,7);let saved=fixture.settings.snapshot().unwrap();
        crate::economic::usegift::set_switch_hook(Box::new(move|_|match case {0=>legacy_receipt(&source,7,old_pending()),1=>replace_receipt(&receipt),2=>{fs::write(receipt.with_extension("lock"),b"").unwrap();},_=>{let folder=source.join("story_sweep_receipts");let detached=source.join("held-story-receipt.json");let retained=source.join("old-story");let raw=fs::read(&receipt).unwrap();fs::rename(&receipt,&detached).unwrap();fs::rename(&folder,&retained).unwrap();let original=retained.join(receipt.file_name().unwrap());fs::rename(&detached,&original).unwrap();assert_eq!(fs::read(original).unwrap(),raw);fs::create_dir(&folder).unwrap();legacy_receipt(&source,7,Value::Null);}}));
        let other=fixture.root.path().join("other");fs::create_dir(&other).unwrap();fs::write(other.join("task_params.json"),b"{}").unwrap();assert!(fixture.settings.import_folder(saved.revision.as_deref(),&other).is_err());assert_eq!(fixture.settings.snapshot().unwrap().revision,saved.revision);
    }
}
#[tokio::test]
async fn story_native_pending_blocks_shared_update_and_source_switch_terminal_rows_are_replayed_before_clear() {
    for pending in [false,true] {let run=public_sweep(sweep_fixture(sweep_options(1),7).await,World::new(7),if pending{Fault::MissingAck}else{Fault::None}).await;let batch=run.batch.unwrap();assert_eq!(batch.results[0].done,usize::from(!pending));
        let other=run.fixture.0.path().join("other");fs::create_dir(&other).unwrap();fs::write(other.join("task_params.json"),b"{}").unwrap();let saved=run.fixture.3.snapshot().unwrap();
        if pending {assert!(run.fixture.3.guildboss_replacement_guard().is_err());assert!(run.fixture.3.import_folder(saved.revision.as_deref(),&other).is_err());}
        else {let guard=run.fixture.3.guildboss_replacement_guard().unwrap();guard.recheck().unwrap();drop(guard);assert!(run.fixture.3.import_folder(saved.revision.as_deref(),&other).map_err(|error|{eprintln!("[story-source-switch] {error}");error}).is_ok());}
    }
    // Preserve the independent original-import absence fence: a later empty
    // caretaker lock is not adopted as provenance merely because Story settled.
    let original=tempfile::tempdir().unwrap();let source=original.path().join("legacy");fs::create_dir(&source).unwrap();
    fs::write(source.join("task_params.json"),serde_json::to_vec(&json!({"arena":options235(0),"sweep":sweep_options(1)})).unwrap()).unwrap();assert!(!source.join("unattended.lock").exists());
    let late=public_sweep(sweep_fixture_source(sweep_options(1),7,Some(source.clone()),NOW).await,World::new(7),Fault::None).await;
    let batch=late.batch.unwrap();assert_eq!(batch.results[0].done,1);assert_eq!(batch.results[0].kind,Kind::Completed);assert_eq!(late.trace.writes.len(),1);assert!(source.join("unattended.lock").exists());
    let path=source.join("diamond_spending.sqlite3");let rows=sweep_rows(&path);assert_eq!(rows.len(),1);assert_eq!(rows[0]["state"],"complete");let saved=late.fixture.3.snapshot().unwrap();
    let other=late.fixture.0.path().join("late-other");fs::create_dir(&other).unwrap();fs::write(other.join("task_params.json"),b"{}").unwrap();assert!(late.fixture.3.import_folder(saved.revision.as_deref(),&other).is_err());assert_eq!(late.fixture.3.snapshot().unwrap().revision,saved.revision);assert_eq!(sweep_rows(&path),rows);
}
#[tokio::test]
async fn story_public_malformed_saved_integer_and_boolean_options_refuse_before_native_query() {
    for options in [json!({"times":true}),json!({"times":100}),json!({"use_max":1}),json!({"allow_tickets":"true"}),json!({"dry_run":0})] {let run=public_sweep(sweep_fixture(options,7).await,World::new(7),Fault::None).await;assert!(run.batch.is_err());assert!(run.trace.commands.is_empty());assert!(run.trace.writes.is_empty());}
}
#[tokio::test]
async fn story_native_cancelled_public_receiver_preserves_original_unknown_and_restart_never_resends() {
    let _catalog=crate::tasks::recruit_entry180_fixture::SweepEntry::enter();
    let fixture=sweep_fixture(sweep_options(5),7).await;let Fixture {root,source,accounts:_,settings:_,authority,actor,peer,native_started}=fixture;
    let (service,execution,_http)=authority.arena315_into_service().await;let signal=Arc::new(tokio::sync::Notify::new());let mut world=World::new(7);world.abandon=Some(signal.clone());let mut peer=peer.unwrap();
    let queued=async {let mut original=Box::pin(service.run_admitted_tasks(vec!["sweep".into()],7,7,"ns_300".into(),execution));
        tokio::select! {biased;_=signal.notified()=>{},_result=&mut original=>panic!("receiver completed before cancellation"),}drop(original);service.disconnect().await;};
    let ((),(),trace)=tokio::join!(queued,actor.unwrap().run(),sweep_peer(&mut peer,&mut world,Fault::MissingAck,native_started,&source));assert_eq!(trace.writes.len(),1);
    let rows=sweep_rows(&source.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),1);assert_ne!(rows[0]["state"],"complete");drop(_catalog);
    let retry=public_sweep(sweep_fixture_source(sweep_options(5),7,Some(source.clone()),NOW).await,World::new(7),Fault::None).await;assert_eq!(retry.batch.unwrap().results[0].kind,Kind::Pending);assert!(retry.trace.writes.is_empty());assert!(!retry.trace.commands.contains(&13000));assert_eq!(sweep_rows(&source.join("diamond_spending.sqlite3")),rows);drop(root);
}
#[tokio::test]
async fn story_native_each_commit_error_recovers_original_attempt_and_never_invents_zero_or_replay() {
    for phase in ["reserved","handed","wire_entered","ack","complete"] {let fixture=sweep_fixture(sweep_options(5),7).await;let source=fixture.source.join("task_params.json");
        crate::transport::story_sweep_native::set_commit_fixture(phase,Box::new(move||equal_replace(&source)));
        let run=public_sweep(fixture,World::new(7),Fault::None).await;let batch=run.batch.unwrap();let complete=phase=="complete";assert_eq!(batch.results[0].done,usize::from(complete),"{phase}");
        assert_eq!(run.trace.writes.len(),usize::from(matches!(phase,"ack"|"complete")),"{phase}");let rows=sweep_rows(&run.fixture.1.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),1);assert_eq!(rows[0]["state"]=="complete",complete);
    }
}
pub(crate) async fn native_story_journal_directory(pending:bool)->(tempfile::TempDir,PathBuf) {
    let run=public_sweep(sweep_fixture(sweep_options(1),7).await,World::new(7),if pending{Fault::MissingAck}else{Fault::OwnPush}).await;assert_eq!(run.batch.unwrap().results[0].done,usize::from(!pending));let (root,source,_,_)=run.fixture;(root,source.join("diamond_spending.sqlite3"))
}
async fn selected_batch(fixture:Fixture,mut world:World,fault:Fault)->(crate::batch::Snapshot,Trace,(tempfile::TempDir,PathBuf,Store)) {
    let _catalog=crate::tasks::recruit_entry180_fixture::SweepEntry::enter();
    let Fixture {root,source,accounts,settings,authority,actor,peer,native_started}=fixture;let account_store=AccountStore::new(accounts);let saved=account_store.snapshot().unwrap();
    let selection=account_store.select_batch(saved.revision.as_deref(),&[saved.accounts[0].id.clone()]).unwrap();
    let (service,admission,http)=authority.recruit180_into_service();http.repeat_first_pending_for_fixture(1);let controller=crate::batch::Controller::connected_recruit180_fixture(service);
    let id=controller.start(crate::batch::Request {accounts:selection,mode:crate::batch::Mode::Tasks,concurrency:1,keys:vec!["sweep".into()],admission}).unwrap();let mut peer=peer.unwrap();
    let monitor=async {tokio::time::timeout(Duration::from_secs(180),async {loop {if !controller.snapshot().await.active {break;}tokio::time::sleep(Duration::from_millis(20)).await;}}).await.unwrap();controller.disconnect_all(&id).await.unwrap();};
    let ((),(),trace)=tokio::join!(monitor,actor.unwrap().run(),sweep_peer(&mut peer,&mut world,fault,native_started,&source));let state=controller.snapshot().await;
    assert_eq!(state.rows.len(),1);assert_eq!(state.rows[0].role.rid,world.rid);assert_eq!(state.keys,vec!["sweep"]);assert_eq!(http.completed().0,0);(state,trace,(root,source,settings))
}
#[tokio::test]
async fn story_selected_batch_uses_original_saved_admission_without_unowned_resource_prefetch_and_retains_prefix_pending() {
    for fault in [Fault::None,Fault::SecondUnknown] {let (state,trace,(_root,source,_store))=selected_batch(sweep_fixture(sweep_options(5),7).await,World::new(7),fault).await;
        let row=&state.rows[0];assert_eq!(row.status,if fault==Fault::None{crate::batch::Status::Completed}else{crate::batch::Status::Pending});assert_eq!(row.results[0].done,if fault==Fault::None{5}else{1});assert_eq!(trace.writes.len(),if fault==Fault::None{5}else{2});assert_eq!(sweep_rows(&source.join("diamond_spending.sqlite3")).len(),trace.writes.len());assert_eq!(row.resources_queried,0);
        if fault==Fault::SecondUnknown {assert_eq!(row.remaining,vec!["sweep"]);}else{assert!(row.remaining.is_empty());}assert_eq!(row.results[0].task,"sweep");
    }
}
#[tokio::test]
async fn story_ready_native_asset_during_wire_sql_wait_invalidates_original_input_before_any_write() {
    let _catalog=crate::tasks::recruit_entry180_fixture::SweepEntry::enter();
    let Fixture {root:_root,source,accounts:_,settings:_,authority,actor,peer,native_started}=sweep_fixture(sweep_options(1),7).await;
    let std_peer=peer.unwrap().into_std().unwrap();let mut push=std_peer.try_clone().unwrap();let mut peer=TcpStream::from_std(std_peer).unwrap();let path=source.join("diamond_spending.sqlite3");let (completed,ended)=std::sync::mpsc::channel();
    crate::transport::story_sweep_native::set_test_hook("wire-sql",Box::new(move |_| {let db=Connection::open(path).unwrap();db.execute_batch("BEGIN EXCLUSIVE").unwrap();std::thread::spawn(move||{std::thread::sleep(Duration::from_millis(120));std::io::Write::write_all(&mut push,&frame(10305,json!({"assets":[{"label":3,"val":9999}]}))).unwrap();db.execute_batch("ROLLBACK").unwrap();completed.send(()).unwrap();});}));
    let (service,execution,_http)=authority.arena315_into_service().await;let mut world=World::new(7);let queued=async{let result=service.run_admitted_tasks(vec!["sweep".into()],7,7,"ns_300".into(),execution).await;service.disconnect().await;result.unwrap()};
    let (batch,(),trace)=tokio::join!(queued,actor.unwrap().run(),sweep_peer(&mut peer,&mut world,Fault::None,native_started,&source));ended.recv_timeout(Duration::from_secs(5)).unwrap();assert_eq!(batch.results[0].done,0);assert_eq!(batch.results[0].kind,Kind::Pending);assert!(trace.writes.is_empty());assert_ne!(sweep_rows(&source.join("diamond_spending.sqlite3"))[0]["state"],"complete");
}
fn copy_native_table(from:&Path,to:&Path,table:&str) {
    assert!(matches!(table,"guildboss_attempts_v1"|"usegift_attempts_v1"));let original=Connection::open_with_flags(from,rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();let sql:String=original.query_row("SELECT sql FROM sqlite_master WHERE name=?",[table],|r|r.get(0)).unwrap();
    let query=format!("SELECT id,identity,role_key,record_json FROM {table} ORDER BY rowid");let mut statement=original.prepare(&query).unwrap();let rows=statement.query_map([],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?,r.get::<_,String>(3)?))).unwrap().collect::<Result<Vec<_>,_>>().unwrap();
    let db=Connection::open(to).unwrap();db.execute_batch(&sql).unwrap();for row in rows {db.execute(&format!("INSERT INTO {table} VALUES (?,?,?,?)"),rusqlite::params![row.0,row.1,row.2,row.3]).unwrap();}
}
#[tokio::test]
async fn story_boss_and_gift_native_rows_share_one_guard_and_each_actual_pending_blocks_replacement_without_second_lock() {
    for blocker in 0..4 {let boss=Box::pin(crate::transport::recruit_native_read::action::guildboss_native_journal_fixture(blocker==1)).await;
        let gift=Box::pin(crate::transport::recruit_native_read::action::usegift_native_journal_fixture(blocker==2)).await;
        let run=public_sweep(sweep_fixture(sweep_options(1),7).await,World::new(7),if blocker==3{Fault::MissingAck}else{Fault::None}).await;assert_eq!(run.batch.unwrap().results[0].done,usize::from(blocker!=3));let path=run.fixture.1.join("diamond_spending.sqlite3");
        copy_native_table(&boss.path().join("legacy/diamond_spending.sqlite3"),&path,"guildboss_attempts_v1");copy_native_table(&gift.path().join("legacy/diamond_spending.sqlite3"),&path,"usegift_attempts_v1");let before=fs::read(&path).unwrap();
        let guard=run.fixture.3.guildboss_replacement_guard();if blocker>0 {assert!(guard.is_err());}else{let guard=guard.unwrap();guard.recheck().unwrap();let second=Connection::open(&path).unwrap();second.busy_timeout(Duration::ZERO).unwrap();assert!(second.execute_batch("BEGIN IMMEDIATE").is_err());drop(second);guard.recheck().unwrap();drop(guard);}assert_eq!(fs::read(&path).unwrap(),before);
    }
}

#[tokio::test]
async fn story_push_shape_native_new_reward_push_and_full_reread_confirm_without_recrediting_the_existing_stack() {
    let run=public_sweep(sweep_fixture(sweep_options(1),7).await,World::new(7),Fault::ShapeNewReward).await;
    let batch=run.batch.unwrap();assert_eq!(batch.results[0].kind,Kind::Completed);assert_eq!(batch.results[0].done,1);assert_eq!(run.trace.writes.len(),1);
    let rows=sweep_rows(&run.fixture.1.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),1);assert_eq!(rows[0]["state"],"complete");
    let facts=&rows[0]["known"]["facts"];assert_eq!(facts["beforeBalances"]["10403"],2);assert_eq!(facts["afterBalances"]["10403"],4);
    assert_eq!(facts["after"]["bags"]["10500"]["items"]["946"]["quantity"],2);
    assert_eq!(facts["after"]["bags"]["10500"]["items"]["947"]["quantity"],2);
    assert!(facts["after"]["bags"]["10500"]["items"]["947"].get("gemstones").is_none());
}
#[tokio::test]
async fn story_push_shape_native_nonempty_ordinary_extensions_foreign_storage_metadata_or_double_debit_stay_pending() {
    for fault in [Fault::ShapeGemstones,Fault::ShapeHoly,Fault::ShapeStorage,Fault::ShapeMetadata,Fault::ShapeDoubleRefund] {
        let mut world=World::new(7);world.used=3;
        let run=public_sweep(sweep_fixture(sweep_options(5),7).await,world,fault).await;let batch=run.batch.unwrap();
        assert_eq!(batch.results[0].kind,Kind::Pending,"{fault:?}");assert_eq!(batch.results[0].done,0);assert_eq!(run.trace.writes.len(),1);
        let rows=sweep_rows(&run.fixture.1.join("diamond_spending.sqlite3"));assert_eq!(rows.len(),1);assert_ne!(rows[0]["state"],"complete");
        assert!(!serde_json::from_slice::<Value>(&fs::read(receipt_path(&run.fixture.1,7)).unwrap()).unwrap()["pending"].is_null());
    }
}

// Added definitions only. UNCOMPILED/UNRUN: root owns actual TCP/native gates.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
enum StoryReadFault {Timeout,Cancel,Partial,Malformed,Eof}
#[inline(never)]
fn story_reads_read_lifecycle(fault:StoryReadFault)->std::pin::Pin<Box<dyn std::future::Future<Output=()>>> {
    Box::pin(story_reads_read_lifecycle_inner(fault))
}
async fn story_reads_read_lifecycle_inner(fault:StoryReadFault) {
    let _catalog=crate::tasks::recruit_entry180_fixture::SweepEntry::enter();
    let fixture=sweep_fixture(sweep_options(1),7).await;
    let params=fs::read(fixture.source.join("task_params.json")).unwrap();
    let saved=fs::read(fixture.root.path().join("settings.protected")).unwrap();
    let accounts_saved=fs::read(&fixture.accounts).unwrap();
    let Fixture {root,source,accounts,settings:_,authority,actor,peer,native_started}=fixture;
    let(service,execution,_http)=authority.arena315_into_service().await;
    let actor=actor.unwrap();let observer=Observer {connected:actor.status.subscribe(),stop:actor.stop.clone(),
        activity_epoch:actor.activity_epoch.clone(),inventory_epoch:actor.inventory_epoch.clone(),diagnostic:actor.diagnostic.clone()};
    let mut peer=peer.unwrap();
    let active=async {
        let batch=service.run_admitted_tasks(vec!["sweep".into()],7,7,"ns_300".into(),execution.clone()).await.unwrap();
        assert_eq!(batch.results.len(),1);assert_eq!(batch.results[0].task,"sweep");
        assert_eq!(batch.results[0].done,0);assert_eq!(batch.results[0].kind,crate::free_rewards::Kind::Failed);
        tokio::time::timeout(Duration::from_secs(3),async {while observer.is_connected(){tokio::task::yield_now().await;}}).await.unwrap();
        assert!(!observer.is_connected());
        assert!(service.run_admitted_tasks(vec!["sweep".into()],7,7,"ns_300".into(),execution).await.is_err());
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
            if command==13000 {
                selected=true;let mut reply=frame(13000,World::new(7).base());
                match fault {
                    StoryReadFault::Timeout=>tokio::time::sleep(Duration::from_secs(7)).await,
                    StoryReadFault::Cancel=>service.cancel(),
                    StoryReadFault::Partial=>{
                        let mut partial=reply.clone();partial.extend([0u8,0,0]);peer.write_all(&partial).await.unwrap();
                        tokio::time::sleep(Duration::from_secs(7)).await;
                    },
                    StoryReadFault::Malformed=>{
                        reply.push(0);let size=u32::from_be_bytes(reply[..4].try_into().unwrap())+1;reply[..4].copy_from_slice(&size.to_be_bytes());
                    },
                    StoryReadFault::Eof=>{peer.shutdown().await.unwrap();},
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
                    value.extend(frame(10302,World::new(7).wallet));value},
                _=>panic!("Unexpected pre-mutation sweep request {command}"),
            };
            peer.write_all(&reply).await.unwrap();
        }
        assert!(selected);assert_eq!(commands.iter().filter(|c|**c==13000).count(),1);
        assert!(!commands.iter().any(|c|matches!(*c,13005|13004|13032|10515|21308|21317)));
    };
    let((),(),())=tokio::join!(active,actor.run(),scripted);
    assert!(sweep_rows(&source.join("diamond_spending.sqlite3")).is_empty());
    let journal=source.join("diamond_spending.sqlite3");
    if journal.exists(){let db=Connection::open_with_flags(&journal,OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        let has_entries:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='entries')",[],|r|r.get(0)).unwrap();
        if has_entries{assert_eq!(db.query_row::<u32,_,_>("SELECT COUNT(*) FROM entries",[],|r|r.get(0)).unwrap(),0);}}
    assert_eq!(fs::read(source.join("task_params.json")).unwrap(),params);
    assert_eq!(fs::read(root.path().join("settings.protected")).unwrap(),saved);assert_eq!(fs::read(accounts).unwrap(),accounts_saved);
}
#[tokio::test]
async fn story_reads_first_native_read_timeout_closes_original_socket_before_late_reply_or_second_service_execution(){story_reads_read_lifecycle(StoryReadFault::Timeout).await;}
#[tokio::test]
async fn story_reads_actual_read_then_service_cancel_closes_original_socket_without_mutation_or_native_attempt(){story_reads_read_lifecycle(StoryReadFault::Cancel).await;}
#[tokio::test]
async fn story_reads_full_reply_with_partial_tcp_tail_closes_before_late_same_command_is_reused(){story_reads_read_lifecycle(StoryReadFault::Partial).await;}
#[tokio::test]
async fn story_reads_malformed_native_read_closes_same_observer_and_preserves_original_source_and_settings(){story_reads_read_lifecycle(StoryReadFault::Malformed).await;}
#[tokio::test]
async fn story_reads_peer_eof_during_native_read_closes_without_fabricating_unknown_mutation(){story_reads_read_lifecycle(StoryReadFault::Eof).await;}

#[tokio::test]
async fn story_reads_two_completed_previews_keep_original_socket_usable_without_native_attempt_or_parameter_edits() {
    let _catalog=crate::tasks::recruit_entry180_fixture::SweepEntry::enter();
    let fixture={let mut options=sweep_options(1);options["dry_run"]=json!(true);sweep_fixture(options,7).await};
    let params=fs::read(fixture.source.join("task_params.json")).unwrap();let saved=fs::read(fixture.root.path().join("settings.protected")).unwrap();
    let Fixture {root,source,accounts:_,settings:_,authority,actor,peer,native_started}=fixture;
    let(service,execution,http)=authority.arena315_into_service().await;http.repeat_first_pending_for_fixture(1);let actor=actor.unwrap();
    let observer=Observer {connected:actor.status.subscribe(),stop:actor.stop.clone(),activity_epoch:actor.activity_epoch.clone(),inventory_epoch:actor.inventory_epoch.clone(),diagnostic:actor.diagnostic.clone()};
    let mut peer=peer.unwrap();let mut world=World::new(7);
    let active=async {
        for _ in 0..2 {let batch=service.run_admitted_tasks(vec!["sweep".into()],7,7,"ns_300".into(),execution.clone()).await.unwrap();
            assert_eq!(batch.results[0].done,0);assert_eq!(batch.results[0].kind,crate::free_rewards::Kind::Skipped);assert!(observer.is_connected());}
        service.disconnect().await;
    };
    let((),(),trace)=tokio::join!(active,actor.run(),sweep_peer(&mut peer,&mut world,Fault::None,native_started,&source));
    let(remaining,requests)=http.completed();assert_eq!(remaining,0);assert_eq!(requests.len(),3);assert_eq!(requests[0],requests[2]);assert_ne!(requests[0],requests[1]);
    assert!(trace.writes.is_empty());assert!(sweep_rows(&source.join("diamond_spending.sqlite3")).is_empty());
    assert_eq!(fs::read(source.join("task_params.json")).unwrap(),params);assert_eq!(fs::read(root.path().join("settings.protected")).unwrap(),saved);
}

#[path="bossrealm_r2_sweep_post_lock_tests.rs"]mod bossrealm_r2_post_lock;

#[path="endless2_r2_sweep_post_lock_tests.rs"]mod endless2_r2_post_lock;
